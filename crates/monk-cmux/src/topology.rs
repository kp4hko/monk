//! Sequential, non-atomic cmux topology discovery (0.65.2 build 113).
//!
//! Contract: `docs/cmux-contract.md` and `docs/cmux-0.65.2-source.md`;
//! sanitized inventory: `tests/fixtures/cmux-0.65.2-topology.json`.
//!
//! UUIDs are routing handles, not process incarnations. Inventory establishes
//! neither a boot identity nor a status baseline. Callers must reconcile moves
//! and closures with their event stream; absence here is not a removal update.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

use crate::{Error, transport::RequestConnection};

// Per enumeration, not per response. Bound query fan-out, retained identities,
// and output even when child lists are empty or surfaces are nonterminal.
const MAX_WINDOWS: usize = 256;
const MAX_WORKSPACES: usize = 4_096;
const MAX_SURFACES: usize = 65_536;
const MAX_LIST_ENTRIES: usize = 65_536;

pub const REQUIRED_METHODS: [&str; 4] = [
    "window.list",
    "workspace.list",
    "surface.list",
    "surface.focus",
];

/// Advertised socket capabilities only; not behavioral/focus certification.
/// Unknown fields are intentionally not retained (notably socket paths).
#[derive(Clone, Debug, Deserialize, PartialEq, Eq)]
pub struct Capabilities {
    pub protocol: String,
    pub version: u64,
    pub methods: BTreeSet<String>,
    pub access_mode: Option<String>,
}

impl Capabilities {
    pub fn validate(&self) -> Result<(), Error> {
        require(
            self.protocol == "cmux-socket"
                && self.version == 2
                && REQUIRED_METHODS.iter().all(|m| self.methods.contains(*m)),
        )
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Route {
    pub window_id: Uuid,
    pub workspace_id: Uuid,
    pub pane_id: Uuid,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Labels {
    pub window: Option<String>,
    pub workspace: Option<String>,
    pub terminal: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TerminalSurface {
    pub id: Uuid,
    pub route: Route,
    pub labels: Labels,
}

impl TerminalSurface {
    /// No records, coverage, health, boot, or incarnation are inferred here.
    /// The caller supplies the independently established runtime/boot identity.
    pub fn to_update(&self, runtime: monk_core::RuntimeKey) -> monk_core::Update {
        monk_core::Update::TopologyUpsert {
            key: monk_core::TerminalKey {
                runtime,
                surface: monk_core::SurfaceId(self.id.to_string()),
                incarnation: monk_core::Incarnation::Unverified,
            },
            route: monk_core::Route {
                window: monk_core::WindowId(self.route.window_id.to_string()),
                workspace: monk_core::WorkspaceId(self.route.workspace_id.to_string()),
                pane: monk_core::PaneId(self.route.pane_id.to_string()),
            },
            labels: monk_core::Labels {
                window: self.labels.window.clone().unwrap_or_default(),
                workspace: self.labels.workspace.clone().unwrap_or_default(),
                terminal: self.labels.terminal.clone().unwrap_or_default(),
            },
        }
    }
}

/// Check the actual wire `methods` array. The fixture's `required_methods`
/// booleans are a sanitized projection, not an alternative wire protocol.
pub async fn check_capabilities(
    conn: &mut RequestConnection,
    cancel: &CancellationToken,
) -> Result<Capabilities, Error> {
    let capabilities: Capabilities = query(conn, "system.capabilities", json!({}), cancel).await?;
    capabilities.validate()?;
    Ok(capabilities)
}

/// Query every explicitly addressed window and workspace. No partial result is
/// returned on malformed/ambiguous inventory or transport failure. A concurrent
/// move can invalidate this pass; callers should reconcile/retry, not infer a
/// closure or fall back to the currently selected window/workspace.
pub async fn enumerate(
    conn: &mut RequestConnection,
    cancel: &CancellationToken,
) -> Result<Vec<TerminalSurface>, Error> {
    let mut budget = InventoryBudget::default();
    let windows: Windows = budget
        .query(conn, InventoryList::Windows, json!({}), cancel)
        .await?;
    let mut identities = Identities::default();
    let mut terminals = Vec::new();
    for window in windows.windows {
        identities.window(&window)?;
        let workspaces: Workspaces = budget
            .query(
                conn,
                InventoryList::Workspaces,
                json!({"window_id": window.id}),
                cancel,
            )
            .await?;
        workspaces.check_route(window.id)?;
        for workspace in workspaces.workspaces {
            identities.workspace(&workspace, window.id)?;
            let surfaces: Surfaces = budget
                .query(
                    conn,
                    InventoryList::Surfaces,
                    json!({"window_id": window.id, "workspace_id": workspace.id}),
                    cancel,
                )
                .await?;
            terminals.extend(identities.surfaces(&window, &workspace, surfaces)?);
        }
    }
    Ok(terminals)
}

#[derive(Clone, Copy)]
enum InventoryList {
    Windows,
    Workspaces,
    Surfaces,
}

impl InventoryList {
    fn schema(self) -> (&'static str, &'static str, usize, usize) {
        match self {
            Self::Windows => ("window.list", "windows", 0, MAX_WINDOWS),
            Self::Workspaces => ("workspace.list", "workspaces", 1, MAX_WORKSPACES),
            Self::Surfaces => ("surface.list", "surfaces", 2, MAX_SURFACES),
        }
    }
}

#[derive(Default)]
struct InventoryBudget {
    counts: [usize; 3],
    total: usize,
}

impl InventoryBudget {
    fn charge(&mut self, list: InventoryList, entries: usize) -> Result<(), Error> {
        let (_, _, index, limit) = list.schema();
        if entries > limit.saturating_sub(self.counts[index])
            || entries > MAX_LIST_ENTRIES.saturating_sub(self.total)
        {
            return Err(Error::Oversized);
        }
        self.counts[index] += entries;
        self.total += entries;
        Ok(())
    }

    async fn query<T: DeserializeOwned>(
        &mut self,
        conn: &mut RequestConnection,
        list: InventoryList,
        params: Value,
        cancel: &CancellationToken,
    ) -> Result<T, Error> {
        let (method, field, _, _) = list.schema();
        let value: Value = conn.request(method, params, cancel).await?;
        // Charge every entry before decoding/filtering or issuing child queries.
        // The transport separately bounds the size of each raw response.
        let entries = value
            .get(field)
            .and_then(Value::as_array)
            .ok_or(Error::Incompatible)?;
        self.charge(list, entries.len())?;
        decode(value)
    }
}

async fn query<T: DeserializeOwned>(
    conn: &mut RequestConnection,
    method: &str,
    params: Value,
    cancel: &CancellationToken,
) -> Result<T, Error> {
    // Decode locally so malformed required fields consistently mean incompatible
    // schema; transport/authentication/cancellation errors pass through unchanged.
    let value: Value = conn.request(method, params, cancel).await?;
    decode(value)
}

fn decode<T: DeserializeOwned>(value: Value) -> Result<T, Error> {
    // Never include the raw reply or serde's potentially private field values.
    serde_json::from_value(value).map_err(|_| Error::Incompatible)
}

fn require(valid: bool) -> Result<(), Error> {
    if valid {
        Ok(())
    } else {
        Err(Error::Incompatible)
    }
}

fn matches_route(returned: Option<Uuid>, expected: Uuid) -> Result<(), Error> {
    require(!expected.is_nil() && returned.is_none_or(|id| !id.is_nil() && id == expected))
}

// A present routing field must be a UUID, not null. Optional titles may be null.
fn present_uuid<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Uuid>, D::Error> {
    Uuid::deserialize(d).map(Some)
}

#[derive(Deserialize)]
struct Windows {
    windows: Vec<Window>,
}

#[derive(Deserialize)]
struct Window {
    id: Uuid,
    title: Option<String>,
    #[serde(default, deserialize_with = "present_uuid")]
    window_id: Option<Uuid>,
}

#[derive(Deserialize)]
struct Workspaces {
    workspaces: Vec<Workspace>,
    #[serde(default, deserialize_with = "present_uuid")]
    window_id: Option<Uuid>,
}

impl Workspaces {
    fn check_route(&self, window: Uuid) -> Result<(), Error> {
        matches_route(self.window_id, window)
    }
}

#[derive(Deserialize)]
struct Workspace {
    id: Uuid,
    title: Option<String>,
    #[serde(default, deserialize_with = "present_uuid")]
    window_id: Option<Uuid>,
    #[serde(default, deserialize_with = "present_uuid")]
    workspace_id: Option<Uuid>,
}

#[derive(Deserialize)]
struct Surfaces {
    surfaces: Vec<Surface>,
    #[serde(default, deserialize_with = "present_uuid")]
    window_id: Option<Uuid>,
    #[serde(default, deserialize_with = "present_uuid")]
    workspace_id: Option<Uuid>,
}

#[derive(Deserialize)]
struct Surface {
    id: Uuid,
    pane_id: Uuid,
    #[serde(rename = "type")]
    kind: String,
    title: Option<String>,
    #[serde(default, deserialize_with = "present_uuid")]
    window_id: Option<Uuid>,
    #[serde(default, deserialize_with = "present_uuid")]
    workspace_id: Option<Uuid>,
    #[serde(default, deserialize_with = "present_uuid")]
    surface_id: Option<Uuid>,
}

#[derive(Default)]
struct Identities {
    windows: BTreeSet<Uuid>,
    workspaces: BTreeSet<Uuid>,
    surfaces: BTreeSet<Uuid>,
    // Multiple tabs may legitimately share one pane, but not across routes.
    panes: BTreeMap<Uuid, (Uuid, Uuid)>,
}

impl Identities {
    fn window(&mut self, window: &Window) -> Result<(), Error> {
        matches_route(window.window_id, window.id)?;
        require(self.windows.insert(window.id))
    }

    fn workspace(&mut self, workspace: &Workspace, window: Uuid) -> Result<(), Error> {
        matches_route(workspace.window_id, window)?;
        matches_route(workspace.workspace_id, workspace.id)?;
        require(self.workspaces.insert(workspace.id))
    }

    fn surfaces(
        &mut self,
        window: &Window,
        workspace: &Workspace,
        reply: Surfaces,
    ) -> Result<Vec<TerminalSurface>, Error> {
        matches_route(reply.window_id, window.id)?;
        matches_route(reply.workspace_id, workspace.id)?;
        let mut terminals = Vec::new();
        for surface in reply.surfaces {
            matches_route(surface.window_id, window.id)?;
            matches_route(surface.workspace_id, workspace.id)?;
            matches_route(surface.surface_id, surface.id)?;
            require(!surface.pane_id.is_nil())?;
            require(self.surfaces.insert(surface.id))?;
            let route = (window.id, workspace.id);
            if let Some(previous) = self.panes.insert(surface.pane_id, route) {
                require(previous == route)?;
            }
            // Validate identities even for excluded types: duplicates involving a
            // browser must not hide a contradictory terminal identity.
            if surface.kind == "terminal" {
                terminals.push(TerminalSurface {
                    id: surface.id,
                    route: Route {
                        window_id: window.id,
                        workspace_id: workspace.id,
                        pane_id: surface.pane_id,
                    },
                    labels: Labels {
                        window: window.title.clone(),
                        workspace: workspace.title.clone(),
                        terminal: surface.title,
                    },
                });
            }
        }
        Ok(terminals)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(n: u128) -> Uuid {
        Uuid::from_u128(n)
    }

    fn context() -> (Window, Workspace) {
        (
            decode(json!({"id": id(1)})).unwrap(),
            decode(json!({"id": id(2)})).unwrap(),
        )
    }

    fn surface(n: u128, pane: u128, kind: &str) -> Value {
        json!({"id": id(n), "pane_id": id(pane), "type": kind})
    }

    #[test]
    fn inventory_limits_are_inclusive_cumulative_and_overflow_safe() {
        for (list, limit) in [
            (InventoryList::Windows, MAX_WINDOWS),
            (InventoryList::Workspaces, MAX_WORKSPACES),
            (InventoryList::Surfaces, MAX_SURFACES),
        ] {
            let mut budget = InventoryBudget::default();
            budget.charge(list, limit - 1).unwrap();
            budget.charge(list, 1).unwrap();
            budget.charge(list, 0).unwrap();
            let counts = budget.counts;
            assert!(matches!(budget.charge(list, 1), Err(Error::Oversized)));
            assert!(matches!(
                budget.charge(list, usize::MAX),
                Err(Error::Oversized)
            ));
            assert_eq!(budget.counts, counts);
            assert_eq!(budget.total, limit);
        }
    }

    #[test]
    fn aggregate_budget_counts_parents_and_all_surface_types() {
        let mut budget = InventoryBudget::default();
        // These parents count even if every child list is empty.
        budget.charge(InventoryList::Windows, MAX_WINDOWS).unwrap();
        budget
            .charge(InventoryList::Workspaces, MAX_WORKSPACES)
            .unwrap();
        budget.charge(InventoryList::Surfaces, 0).unwrap();
        assert_eq!(budget.total, MAX_WINDOWS + MAX_WORKSPACES);
        let remaining = MAX_LIST_ENTRIES - budget.total;
        budget.charge(InventoryList::Surfaces, remaining).unwrap();
        assert!(remaining < MAX_SURFACES);
        assert!(matches!(
            budget.charge(InventoryList::Surfaces, 1),
            Err(Error::Oversized)
        ));

        let (window, workspace) = context();
        let mut seen = Identities::default();
        let mut budget = InventoryBudget::default();
        for kind in ["terminal", "browser", "future"] {
            let reply: Surfaces = decode(json!({"surfaces": [surface(
                10 + budget.total as u128, 4, kind
            )]}))
            .unwrap();
            budget
                .charge(InventoryList::Surfaces, reply.surfaces.len())
                .unwrap();
            assert_eq!(
                seen.surfaces(&window, &workspace, reply).unwrap().len(),
                usize::from(kind == "terminal")
            );
        }
        assert_eq!(budget.total, 3);
    }

    #[test]
    fn nil_routing_handles_are_rejected_including_nonterminal_panes() {
        let (window, workspace) = context();
        let nil_window: Window = decode(json!({"id": Uuid::nil()})).unwrap();
        assert!(Identities::default().window(&nil_window).is_err());
        let nil_workspace: Workspace = decode(json!({"id": Uuid::nil()})).unwrap();
        assert!(
            Identities::default()
                .workspace(&nil_workspace, window.id)
                .is_err()
        );
        for kind in ["terminal", "browser", "future"] {
            for field in ["id", "pane_id", "window_id", "workspace_id", "surface_id"] {
                let mut value = surface(3, 4, kind);
                value[field] = json!(Uuid::nil());
                assert!(
                    Identities::default()
                        .surfaces(
                            &window,
                            &workspace,
                            decode(json!({"surfaces": [value]})).unwrap()
                        )
                        .is_err()
                );
            }
        }
    }

    #[test]
    fn fixture_decodes_and_normalizes_without_status_claims() {
        let fixture: Value =
            serde_json::from_str(include_str!("../tests/fixtures/cmux-0.65.2-topology.json"))
                .unwrap();
        let mut caps = fixture["capabilities"].clone();
        caps["methods"] = json!(
            caps["required_methods"]
                .as_object()
                .unwrap()
                .iter()
                .filter(|(_, v)| v.as_bool() == Some(true))
                .map(|(k, _)| k.clone())
                .collect::<Vec<_>>()
        );
        decode::<Capabilities>(caps).unwrap().validate().unwrap();
        let responses = fixture["responses"].as_array().unwrap();
        let windows: Windows = decode(responses[0]["result"].clone()).unwrap();
        let window = &windows.windows[0];
        let workspaces: Workspaces = decode(responses[1]["result"].clone()).unwrap();
        let mut seen = Identities::default();
        seen.window(window).unwrap();
        let mut terminals = Vec::new();
        for (workspace, response) in workspaces.workspaces.iter().zip(&responses[2..]) {
            seen.workspace(workspace, window.id).unwrap();
            assert_eq!(response["params"]["window_id"], json!(window.id));
            assert_eq!(response["params"]["workspace_id"], json!(workspace.id));
            terminals.extend(
                seen.surfaces(
                    window,
                    workspace,
                    decode(response["result"].clone()).unwrap(),
                )
                .unwrap(),
            );
        }
        assert_eq!(terminals.len(), 3);
        let runtime = monk_core::RuntimeKey {
            runtime: monk_core::RuntimeId::from("supplied"),
            boot: monk_core::BootId::from("supplied"),
        };
        match terminals[0].to_update(runtime.clone()) {
            monk_core::Update::TopologyUpsert { key, route, labels } => {
                assert_eq!(key.runtime, runtime);
                assert_eq!(key.incarnation, monk_core::Incarnation::Unverified);
                assert_eq!(route.window.0, window.id.to_string());
                assert_eq!(labels, monk_core::Labels::default());
            }
            _ => panic!("expected only a topology upsert"),
        }
    }

    #[test]
    fn capabilities_require_wire_fields_and_all_four_methods() {
        let good = json!({"protocol": "cmux-socket", "version": 2,
            "methods": REQUIRED_METHODS, "future": {"anything": true}});
        decode::<Capabilities>(good.clone())
            .unwrap()
            .validate()
            .unwrap();
        for (field, bad) in [
            ("protocol", json!("other")),
            ("version", json!(3)),
            (
                "methods",
                json!(["window.list", "workspace.list", "surface.list"]),
            ),
        ] {
            let mut value = good.clone();
            value[field] = bad;
            assert!(decode::<Capabilities>(value).unwrap().validate().is_err());
        }
        for field in ["protocol", "version", "methods"] {
            let mut value = good.clone();
            value.as_object_mut().unwrap().remove(field);
            assert!(decode::<Capabilities>(value).is_err());
        }
        assert!(
            decode::<Capabilities>(json!({"protocol": "cmux-socket",
            "version": 2, "required_methods": {"window.list": true}}))
            .is_err()
        );
    }

    #[test]
    fn required_fields_and_uuid_routes_are_strict_unknown_fields_are_not() {
        for value in [json!({}), json!({"surfaces": null})] {
            assert!(decode::<Surfaces>(value).is_err());
        }
        for field in ["id", "pane_id", "type"] {
            let mut value = surface(3, 4, "terminal");
            value.as_object_mut().unwrap().remove(field);
            assert!(decode::<Surface>(value).is_err());
        }
        for field in ["id", "pane_id", "window_id", "workspace_id", "surface_id"] {
            for bad in [Value::Null, json!("surface:1"), json!(42)] {
                let mut value = surface(3, 4, "terminal");
                value[field] = bad;
                assert!(decode::<Surface>(value).is_err());
            }
        }
        let mut value = surface(3, 4, "terminal");
        value["future"] = json!({"private": "ignored"});
        value["title"] = Value::Null;
        assert!(decode::<Surface>(value).is_ok());
    }

    #[test]
    fn list_schemas_and_optional_labels_are_typed() {
        for value in [
            json!({}),
            json!({"windows": null}),
            json!({"windows": {}}),
            json!({"windows": [{"id": "window:1"}]}),
        ] {
            assert!(decode::<Windows>(value).is_err());
        }
        for value in [
            json!({}),
            json!({"workspaces": null}),
            json!({"workspaces": [{}]}),
            json!({"workspaces": [], "window_id": null}),
        ] {
            assert!(decode::<Workspaces>(value).is_err());
        }
        for title in [json!(false), json!(42), json!([]), json!({})] {
            assert!(decode::<Window>(json!({"id": id(1), "title": title})).is_err());
            assert!(decode::<Workspace>(json!({"id": id(2), "title": title})).is_err());
            let mut value = surface(3, 4, "terminal");
            value["title"] = title;
            assert!(decode::<Surface>(value).is_err());
        }
        let window: Window = decode(json!({"id": id(1), "title": "window"})).unwrap();
        let workspace: Workspace = decode(json!({"id": id(2), "title": "workspace"})).unwrap();
        let mut value = surface(3, 4, "terminal");
        value["title"] = json!("terminal");
        let terminals = Identities::default()
            .surfaces(
                &window,
                &workspace,
                decode(json!({"surfaces": [value]})).unwrap(),
            )
            .unwrap();
        assert_eq!(
            terminals[0].labels,
            Labels {
                window: Some("window".into()),
                workspace: Some("workspace".into()),
                terminal: Some("terminal".into()),
            }
        );
    }

    #[test]
    fn window_and_workspace_aliases_must_agree_with_explicit_route() {
        let window: Window = decode(json!({"id": id(1), "window_id": id(99)})).unwrap();
        assert!(Identities::default().window(&window).is_err());
        let workspaces: Workspaces =
            decode(json!({"workspaces": [], "window_id": id(99)})).unwrap();
        assert!(workspaces.check_route(id(1)).is_err());
        for field in ["window_id", "workspace_id"] {
            let mut value = json!({"id": id(2)});
            value[field] = json!(id(99));
            let workspace = decode(value).unwrap();
            assert!(Identities::default().workspace(&workspace, id(1)).is_err());
        }
    }

    #[test]
    fn filters_types_but_checks_duplicates_and_all_returned_routes() {
        let (window, workspace) = context();
        let mut seen = Identities::default();
        seen.window(&window).unwrap();
        assert!(seen.window(&window).is_err());
        seen.workspace(&workspace, window.id).unwrap();
        assert!(seen.workspace(&workspace, id(99)).is_err());
        let reply = decode(json!({"surfaces": [surface(3, 4, "terminal"),
            surface(5, 4, "browser"), surface(6, 4, "future")]}))
        .unwrap();
        assert_eq!(seen.surfaces(&window, &workspace, reply).unwrap().len(), 1);
        assert!(
            seen.surfaces(
                &window,
                &workspace,
                decode(json!({"surfaces": [surface(3, 4, "browser")]})).unwrap()
            )
            .is_err()
        );
        for field in ["window_id", "workspace_id", "surface_id"] {
            let mut value = surface(7, 8, "browser");
            value[field] = json!(id(99));
            assert!(
                Identities::default()
                    .surfaces(
                        &window,
                        &workspace,
                        decode(json!({"surfaces": [value]})).unwrap()
                    )
                    .is_err()
            );
        }
        for field in ["window_id", "workspace_id"] {
            let mut reply = json!({"surfaces": []});
            reply[field] = json!(id(99));
            assert!(
                Identities::default()
                    .surfaces(&window, &workspace, decode(reply).unwrap())
                    .is_err()
            );
        }
        let other: Workspace = decode(json!({"id": id(99)})).unwrap();
        assert!(
            seen.surfaces(
                &window,
                &other,
                decode(json!({"surfaces": [surface(10, 4, "terminal")]})).unwrap()
            )
            .is_err()
        );
    }
}
