//! Step-5 native shell for pinned Rune a990f2b.
//!
//! All native objects and model mutations live on Rune's main/event thread.
//! Worker owns transport I/O; a bounded UI timer drains it even while hidden.
//! Native launcher/Spaces/focus behavior still requires a macOS smoke test.

use std::{
    cell::RefCell,
    rc::Rc,
    sync::{Arc, Mutex},
    time::Duration,
};

use monk_app::{
    native_activation::{self, Handoff},
    panel::{Panel, health_copy},
    placement::{PANEL_SIZE, place_panel, valid_scale},
    presentation::{health_label, session_details, session_label, summary_counts, tray_tooltip},
    worker::{Config, Worker},
};
use monk_core::{Health, Section};
use rune::{
    App, AppHandle, AppSpec, Color, Cx, Display, DisplayTarget, El, Key, KeyEvent,
    OverlayPlacement, RunOptions, ScrollSpec, Span, TextEdit, Tray, TrayEvent, TrayIcon, TrayItem,
    TraySpec, Tx, WindowOptions, WindowSpec, col, row, text, text_input,
};

type TraySlot = Arc<Mutex<Option<Tray>>>;

struct Shell {
    panel: Panel,
    edit: TextEdit,
    password: TextEdit,
    worker: Option<Worker>,
    handoff: Option<Handoff>,
    me: Option<AppHandle<Shell>>,
    tray: TraySlot,
    shortcut: String,
    shortcut_error: Option<String>,
    tray_copy: String,
    // Logical height budget for the display sampled on reveal, not the current
    // (possibly content-fitted) viewport: using that would prevent growing again.
    max_panel_height: f32,
}

impl Shell {
    fn new(tray: TraySlot, shortcut: String) -> Self {
        let mut edit = TextEdit::new("");
        edit.focused = true;
        let mut password = TextEdit::new("");
        password.set_secure(true);
        Self {
            panel: Panel::default(),
            edit,
            password,
            worker: None,
            handoff: None,
            me: None,
            tray,
            shortcut,
            shortcut_error: None,
            tray_copy: String::new(),
            max_panel_height: PANEL_SIZE.1,
        }
    }

    fn dismiss(&mut self, tx: &mut Tx) {
        self.panel.close();
        self.password.clear();
        self.password.focused = false;
        // Hide, rather than destroy, the warmed native launcher and its tree.
        if let Some(me) = &self.me {
            me.hide();
        } else {
            tx.close_window();
        }
        if let Some(tray) = self.tray.lock().unwrap().as_ref() {
            tray.set_highlighted(false);
        }
    }

    fn toggle(&mut self, tx: &mut Tx) {
        if self.panel.is_open() {
            self.dismiss(tx);
        } else {
            self.reveal();
        }
    }

    fn reveal(&mut self) {
        if let Some(worker) = &mut self.worker {
            worker.drain(&mut self.panel);
        }
        self.panel.open();
        self.edit = TextEdit::new(&self.panel.query);
        self.edit.focused = true;
        // Sample fresh geometry on the main thread: monitors/Dock can change.
        let rect = self.tray.lock().unwrap().as_ref().and_then(Tray::rect);
        let displays = rune::displays();
        let tray_display = rect.and_then(|r| display_at_tray(&displays, r));
        let display = tray_display.or_else(|| displays.iter().find(|d| d.primary));
        if let (Some(me), Some(display)) = (&self.me, display) {
            let anchored = tray_display.and(rect);
            let ((wx, wy), (ww, wh)) = display.work_area();
            let scale = valid_scale(display.scale);
            let placed = place_panel(
                [wx as f64, wy as f64, ww as f64, wh as f64],
                anchored.map(|r| r.map(f64::from)),
                scale,
            );
            self.max_panel_height = (placed[3] / scale) as f32;
            // Tray::rect and work_area are TOP-DOWN PHYSICAL pixels. Do not flip
            // Y again or scale global origins. Rect placement takes DISPLAY-LOCAL
            // POINTS and an explicit display identity (avoids mixed-DPI ambiguity
            // in set_position's overlapping physical desktop rectangles).
            me.place(
                display
                    .id
                    .clone()
                    .map(DisplayTarget::Id)
                    .unwrap_or(DisplayTarget::Primary),
                OverlayPlacement::Rect {
                    x: ((placed[0] - display.position.0 as f64) / scale) as f32,
                    y: ((placed[1] - display.position.1 as f64) / scale) as f32,
                    width: (placed[2] / scale) as f32,
                    height: (placed[3] / scale) as f32,
                },
            );
            me.open();
        } else {
            self.max_panel_height = PANEL_SIZE.1;
            if let Some(me) = &self.me {
                me.open();
            }
        }
        if let Some(tray) = self.tray.lock().unwrap().as_ref() {
            tray.set_highlighted(true);
        }
    }

    fn authenticate(&mut self) {
        let password = std::mem::take(&mut self.password.text);
        self.password.clear();
        self.password.focused = false;
        if let Some(worker) = &mut self.worker
            && !worker.password(password)
        {
            self.panel.message =
                Some("Connection action queue is full — re-enter password and retry".into());
        }
    }

    fn activate(&mut self, index: usize) {
        // Revalidate against the newest model, never dispatch an index captured
        // from a freshly sorted list. Panel targets are frozen for this opening.
        if let Some(worker) = &mut self.worker {
            worker.drain(&mut self.panel);
        }
        let Some(intent) = self.panel.target(index) else {
            self.panel.message = Some("Session no longer available".into());
            return;
        };
        if !self
            .worker
            .as_mut()
            .is_some_and(|worker| worker.focus(intent))
        {
            self.panel.message = Some("Focus unavailable or already pending — retry".into());
            return;
        }
        // Rune's launcher is nonactivating: key focus is not app activation.
        // Become active on this explicit user action, then yield to the exact
        // socket peer before allowing focus RPCs. Keep the panel until handoff.
        native_activation::begin_user_action();
        self.panel.message = None;
        // No Monk acknowledgement: stream dismissal record sets reduce normally.
    }
}

pub fn run() -> Result<(), String> {
    let config = Config::from_env()?;
    let shortcut = config.shortcut.clone();
    let tray_slot: TraySlot = Arc::new(Mutex::new(None));
    let retained = tray_slot.clone();
    let failure = Rc::new(RefCell::new(None::<String>));
    let factory_failure = failure.clone();
    let result = rune::try_run_windows_with(RunOptions { accessory: true }, move |_| {
        let spec = AppSpec {
            poll: Some(poll),
            on_key: Some(shell_key),
            ..AppSpec::new(
                "Monk",
                PANEL_SIZE,
                || unreachable!("Shell uses App::init"),
                panel_view,
            )
        };
        let app = App::new(spec)
            .windowless()
            .keep_running()
            .fit_content_height();
        let handle = app.handle();
        let callbacks = handle.clone();
        let tray_spec = TraySpec::new("dev.monk.app", "Monk", tray_icon([0; 3]))
            .tooltip(tray_tooltip(Health::Connecting))
            .menu(vec![
                TrayItem::action("open", "Open Monk"),
                TrayItem::action("retry", "Retry connection"),
                TrayItem::Separator,
                TrayItem::action("quit", "Quit Monk"),
            ]);
        // Rune requires Send+Sync callbacks; only enqueue short main-thread updates.
        let tray = match Tray::new(tray_spec, move |event| match event {
            TrayEvent::Activate { .. } => callbacks.update(|s, tx| s.toggle(tx)),
            TrayEvent::Menu(id) => match id.as_str() {
                "open" => callbacks.update(|s, _| s.reveal()),
                "retry" => callbacks.update(|s, _| {
                    if let Some(w) = &mut s.worker {
                        w.retry();
                    }
                }),
                "quit" => callbacks.quit(),
                _ => {}
            },
            _ => {}
        }) {
            Ok(tray) => tray,
            Err(error) => {
                *factory_failure.borrow_mut() =
                    Some(format!("could not create menu-bar item: {error}"));
                return Vec::new();
            }
        };
        tray.set_title("");
        tray.set_accessibility_label("Monk — connecting; session counts unknown");
        *retained.lock().unwrap() = Some(tray);
        let init_tray = retained.clone();
        let init_shortcut = shortcut.clone();
        let app = app
            .init(move || {
                let mut s = Shell::new(init_tray, init_shortcut);
                s.me = Some(handle);
                s.worker = Some(Worker::start(config));
                s
            })
            .global_shortcut(&shortcut, |s, _| s.reveal())
            .on_focus(|s, focused, tx| {
                if !focused {
                    s.dismiss(tx);
                }
            })
            .on_close(|s, _| {
                s.panel.close();
                if let Some(tray) = s.tray.lock().unwrap().as_ref() {
                    tray.set_highlighted(false);
                }
            });
        vec![WindowSpec::from_app("panel", app).configured_options(WindowOptions::launcher_panel())]
    });
    // Remove the native item on the same thread, breaking all retained callback handles.
    drop(tray_slot.lock().unwrap().take());
    if let Some(error) = failure.borrow_mut().take() {
        return Err(error);
    }
    result
}

fn poll(s: &mut Shell, _: f64, tx: &mut Tx) -> bool {
    tx.wake_after(Duration::from_millis(150));
    let before = (
        s.panel.view.clone(),
        s.panel.health,
        s.panel.message.clone(),
    );
    if let Some(worker) = &mut s.worker {
        worker.drain(&mut s.panel);
    }
    // Native objects never cross the worker boundary. The readiness handshake
    // retains the exact application and yields before worker-side focus starts.
    let (preparation, completion) = s
        .worker
        .as_mut()
        .map(|worker| (worker.take_preparation(), worker.take_focus_completion()))
        .unwrap_or((None, None));
    let mut native_error = None;
    if let Some(preparation) = preparation {
        match Handoff::prepare(preparation) {
            Ok(handoff) => s.handoff = Some(handoff),
            Err(error) => native_error = Some(error),
        }
    }
    if let Some(handoff) = &mut s.handoff
        && let Err(error) = handoff.poll(s.panel.is_open())
    {
        s.handoff = None;
        native_error = Some(error);
    }
    if let Some(success) = completion
        && let Some(handoff) = s.handoff.take()
        && success
    {
        match handoff.finish(s.panel.is_open()) {
            Ok(()) => s.dismiss(tx),
            Err(error) => native_error = Some(error),
        }
    }
    if let Some(error) = native_error {
        if let Some(worker) = &mut s.worker {
            worker.focus_failure(error.into());
        }
        s.panel.message = Some(error.into());
    }
    let mut changed =
        before.0 != s.panel.view || before.1 != s.panel.health || before.2 != s.panel.message;
    if let Some(me) = &s.me {
        let errors = me.take_shortcut_errors();
        if !errors.is_empty() {
            let error = format!(
                "Shortcut {} unavailable: {}. Use the menu-bar item.",
                s.shortcut,
                errors
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join("; ")
            );
            eprintln!("Monk: {error}");
            s.shortcut_error = Some(error);
            changed = true;
        }
    }
    let copy = summary(&s.panel);
    let accessible = format!(
        "Monk — {copy}; {}{}",
        health_copy(s.panel.health),
        s.shortcut_error
            .as_ref()
            .map(|e| format!("; {e}"))
            .unwrap_or_default()
    );
    if accessible != s.tray_copy {
        if let Some(tray) = s.tray.lock().unwrap().as_ref() {
            let (needs_you, working, no_status) = summary_counts(&s.panel.view);
            if let Err(error) = tray.set_icon(tray_icon([needs_you, working, no_status])) {
                eprintln!("Monk: could not update menu-bar count chips: {error}");
            }
            tray.set_tooltip(tray_tooltip(s.panel.health));
            tray.set_accessibility_label(&accessible);
        }
        s.tray_copy = accessible;
    }
    changed
}

fn summary(p: &Panel) -> String {
    let v = &p.view;
    let incomplete = p.health != Health::Connected || !v.all_discovered_current;
    format!(
        "{} known need you · {} known working · {} unknown · {} stale · {} confirmed empty{}",
        v.known_needs_you,
        v.known_working,
        v.unknown,
        v.stale,
        v.confirmed_empty,
        if incomplete {
            " — totals unknown (not zero)"
        } else {
            ""
        }
    )
}

fn shell_key(s: &mut Shell, event: &KeyEvent, tx: &mut Tx) -> bool {
    if s.password.focused && !matches!(event.key, Key::Escape | Key::Command('q')) {
        return false;
    }
    match &event.key {
        Key::Escape => s.dismiss(tx),
        Key::Command('q') => tx.quit(),
        Key::Tab => {
            s.edit.focused = !s.edit.focused;
        }
        Key::Down | Key::Up => {
            s.edit.focused = false;
            s.panel
                .move_selection(if event.key == Key::Down { 1 } else { -1 });
            tx.scroll_into_view(format!("target-{}", s.panel.selected));
        }
        Key::Enter => s.activate(s.panel.selected),
        Key::Command(c @ '1'..='9') => s.activate((*c as u8 - b'1') as usize),
        // Bare digits are shortcuts when search does not own keyboard input.
        Key::Text(value)
            if !s.edit.focused
                && value.len() == 1
                && matches!(value.as_bytes()[0], b'1'..=b'9') =>
        {
            s.activate((value.as_bytes()[0] - b'1') as usize);
        }
        _ => return false,
    }
    true
}

fn panel_view(s: &Shell, cx: &mut Cx<Shell>) -> El {
    let ink = Color::WHITE;
    let muted = Color::WHITE.alpha(0.72);
    let attention = rune::oklch(0.86, 0.16, 90.0);
    let working = rune::oklch(0.78, 0.18, 145.0);
    let selection = cx.accent().alpha(0.3);
    let line = |value: String| {
        text(value)
            .w_full()
            .min_w(0.0)
            .shrink_by(0.0)
            .wrap_anywhere()
            .color(muted)
    };
    let field = text_input(&s.edit, rune::tok::type_::BODY.lh(26.0))
        .key("search")
        .shrink_by(0.0)
        .label("Search sessions")
        .single_line()
        .w_full()
        .color(ink)
        .placeholder("Search sessions", muted)
        .on_edit(|s: &mut Shell| &mut s.edit)
        .on_input_change(|s: &mut Shell, _| s.panel.search(s.edit.text.clone()))
        .on_input_key(shell_key)
        .on_submit(|s: &mut Shell, _| s.activate(s.panel.selected));
    let (needs_you, working_count, no_status) = summary_counts(&s.panel.view);
    let mut body = col().w_full().gap(8.0).child(
        row()
            .w_full()
            .flex_wrap()
            .gap(8.0)
            .child(text(format!("{needs_you} need you")).color(attention))
            .child(text(format!("{working_count} working")).color(working))
            .child(text(format!("{no_status} no status / unknown")).color(muted)),
    );
    if matches!(
        s.panel.health,
        Health::AuthenticationRequired | Health::AuthenticationFailed
    ) {
        body = body
            .child(
                text_input(&s.password, rune::tok::type_::BODY.lh(26.0))
                    .key("password")
                    .label("cmux socket password (memory only)")
                    .single_line()
                    .secure()
                    .w_full()
                    .color(ink)
                    .placeholder("Socket password — Return to connect", muted)
                    .on_edit(|s: &mut Shell| &mut s.password)
                    .on_submit(|s: &mut Shell, _| s.authenticate()),
            )
            .child(line(
                "Password is held in memory only, never read from cmux settings or saved.".into(),
            ));
    }
    for source in &s.panel.view.sources {
        body = body.child(line(format!(
            "Source {} — {}",
            source.runtime.runtime.0,
            health_label(source.health)
        )));
    }
    if let Some(error) = &s.shortcut_error {
        body = body.child(line(error.clone()));
    }
    if let Some(message) = &s.panel.message {
        body = body.child(line(message.clone()).key("message").color(ink));
    }
    let rows = s.panel.rows();
    if rows.is_empty() {
        body = body.child(line(if s.panel.query.is_empty() {
            "No discovered sessions.".into()
        } else {
            "No matching sessions.".into()
        }));
    }
    for (index, (key, session)) in rows.into_iter().enumerate() {
        let label = match session {
            Some(ref session) => session_label(session),
            None => format!("{} — no longer available", key.surface.0),
        };
        let row_label = format!("{}  {label}", index + 1);
        let status_start = row_label
            .rfind(" — ")
            .map_or(0, |offset| offset + " — ".len());
        let status_color = match session.as_ref().map(|session| session.section) {
            Some(Section::NeedsYou) => attention,
            Some(Section::Working) => working,
            _ => muted,
        };
        let status_span = Span::new(status_start, row_label.len()).color(status_color);
        body = body.child(
            col()
                .key(format!("target-{index}"))
                .role("button")
                .label(format!(
                    "{}Session {}: {label}",
                    if index == s.panel.selected {
                        "Selected. "
                    } else {
                        ""
                    },
                    index + 1
                ))
                .help(
                    session
                        .as_ref()
                        .map(session_details)
                        .unwrap_or_else(|| "Unavailable".into()),
                )
                .focusable(true)
                .w_full()
                .min_w(0.0)
                .gap(4.0)
                .padding(8.0)
                .radius(6.0)
                .fill(if index == s.panel.selected {
                    selection
                } else {
                    Color::TRANSPARENT
                })
                .child(line(row_label).color(ink).spans(vec![status_span]))
                .on_key_preview(shell_key)
                .on_press(move |s: &mut Shell| {
                    s.panel.selected = index;
                    s.activate(index);
                }),
        );
    }
    body = body.child(
        row()
            .role("button")
            .label("Activate selected session")
            .key("activate")
            .focusable(true)
            .padding(8.0)
            .child(text("Activate selected (Return)").color(ink))
            .on_press(|s: &mut Shell| s.activate(s.panel.selected)),
    );
    col()
        .key("monk-panel")
        .role("dialog")
        .label("Monk session launcher")
        .w_full()
        // Natural height below the cap; only the contents viewport shrinks when
        // the intrinsic height exceeds it. Rune follows this fitted root height.
        .max_h(s.max_panel_height)
        .min_h(0.0)
        .padding(16.0)
        .gap(10.0)
        // The launcher window is transparent, so the rounded corners reveal
        // the desktop instead of an opaque rectangular window background.
        .radius(12.0)
        .clip_rounded(12.0)
        .border(1.0, Color::WHITE.alpha(0.12))
        .fill(rune::oklch(0.2, 0.0, 0.0))
        .child(line(format!("Monk — {}", health_label(s.panel.health))).color(ink))
        .child(field)
        .child(
            col()
                .key("contents")
                .w_full()
                // Keep the content-based flex basis. grow() sets it to zero,
                // collapsing this viewport inside a content-fitted window.
                .shrink()
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(body),
        )
        .child(
            row()
                .role("button")
                .label("Retry source connection")
                .shrink_by(0.0)
                .key("retry")
                .focusable(true)
                .child(text("Retry connection").color(ink))
                .on_press(|s: &mut Shell| {
                    if let Some(w) = &mut s.worker {
                        w.retry();
                    }
                }),
        )
        .child(line(
            "↑/↓ navigate · 1–9 / ⌘1–9 targets · Tab search · Return · Escape".into(),
        ))
        .child(line(format!("Global shortcut: {}", s.shortcut)))
}

fn contains(d: &Display, x: f64, y: f64) -> bool {
    x >= d.position.0 as f64
        && y >= d.position.1 as f64
        && x < d.position.0 as f64 + d.size.0 as f64
        && y < d.position.1 as f64 + d.size.1 as f64
}
fn display_at_tray(displays: &[Display], rect: [i32; 4]) -> Option<&Display> {
    let mut matching = displays.iter().filter(|d| {
        contains(
            d,
            rect[0] as f64 + rect[2] as f64 / 2.0,
            rect[1] as f64 + rect[3] as f64 / 2.0,
        )
    });
    let first = matching.next()?;
    // Rune's per-display physical spaces can overlap at mixed backing scales.
    // Tray::rect has no display identity. Do not pretend an ambiguous match is
    // exact: reveal explicitly falls back to the primary display instead.
    if matching.next().is_some() {
        None
    } else {
        Some(first)
    }
}

fn tray_icon(counts: [usize; 3]) -> TrayIcon {
    let standard = monk_app::tray_chips::render(counts, 1);
    let retina = monk_app::tray_chips::render(counts, 2);
    TrayIcon::rgba(standard.width, standard.height, standard.pixels)
        .with_rgba(retina.width, retina.height, retina.pixels)
        .point_size(standard.width as f32, standard.height as f32)
        // A template image would discard the three semantic chip colors.
        .template(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placement_clamps_negative_origins_retina_and_small_work_areas() {
        assert_eq!(
            place_panel(
                [-2400.0, -600.0, 2400.0, 1600.0],
                Some([-50.0, -650.0, 40.0, 50.0]),
                2.0
            ),
            [-840.0, -588.0, 840.0, 1240.0]
        );
        assert_eq!(
            place_panel([-500.0, 50.0, 320.0, 200.0], None, 2.0),
            [-500.0, 50.0, 320.0, 200.0]
        );
        assert_eq!(
            place_panel(
                [0.0, 24.0, 1440.0, 876.0],
                Some([700.0, 0.0, 20.0, 24.0]),
                1.0
            ),
            [500.0, 30.0, 420.0, 620.0]
        );
    }

    #[test]
    fn ambiguous_physical_display_rectangles_require_explicit_fallback() {
        let d = Display {
            id: None,
            name: None,
            position: (0, 0),
            size: (2000, 1400),
            scale: 2.0,
            primary: true,
        };
        assert!(display_at_tray(std::slice::from_ref(&d), [100, 0, 40, 48]).is_some());
        let mut other = d.clone();
        other.primary = false;
        other.scale = 1.0;
        assert!(display_at_tray(&[d, other], [100, 0, 40, 48]).is_none());
    }

    #[test]
    fn activation_without_worker_reports_unavailable() {
        use monk_core::{
            Coverage, Incarnation, Labels, RuntimeKey, Section, SessionView, Summary, TerminalKey,
        };
        let mut shell = Shell::new(Arc::new(Mutex::new(None)), "cmd+shift+m".into());
        let terminal = TerminalKey {
            runtime: RuntimeKey {
                runtime: "test".into(),
                boot: "boot".into(),
            },
            surface: "surface".into(),
            incarnation: Incarnation::Verified("one".into()),
        };
        shell.panel.view.sessions.push(SessionView {
            terminal,
            labels: Labels::default(),
            coverage: Coverage::Current,
            health: Health::Connected,
            section: Section::OtherKnown,
            summary: Summary::ConfirmedEmpty,
            summary_record: None,
            progress: Some(0.0),
            child_state_counts: Default::default(),
            records: Vec::new(),
            exact_terminal_focus: true,
            acknowledgement_supported: true,
            replacement_safe_focus: true,
        });
        shell.panel.health = Health::Connected;
        shell.panel.open();
        shell.activate(0);
        assert_eq!(
            shell.panel.message.as_deref(),
            Some("Focus unavailable or already pending — retry")
        );
        assert!(shell.panel.selected_session().is_some());
        let mut rt = rune::Runtime::new(
            shell,
            panel_view,
            PANEL_SIZE,
            rune::Env {
                system_dark: true,
                scale: 2.0,
            },
        );
        rt.frame(0.0);
        let elements = rt.elements();
        assert!(
            elements.iter().any(|e| e
                .help
                .as_deref()
                .is_some_and(|help| help.contains("Details — surface surface")
                    && help.contains("Child states:")))
        );
        let visible = elements
            .iter()
            .filter_map(|e| e.text.as_deref())
            .collect::<Vec<_>>()
            .join("\n");
        assert!(visible.contains("Monk — Connected"));
        assert!(visible.contains("No Status · 0%"));
        let contents = elements
            .iter()
            .find(|e| e.key.as_deref() == Some("contents"))
            .unwrap();
        let target = elements
            .iter()
            .find(|e| e.key.as_deref() == Some("target-0"))
            .unwrap();
        assert!(contents.rect[3] > 0.0);
        assert!(target.rect[3] > 0.0);
        assert!(target.rect[1] >= contents.rect[1]);
        assert!(target.rect[1] + target.rect[3] <= contents.rect[1] + contents.rect[3] + 1.0);
        assert!(!visible.contains("Details —"));
        assert!(!visible.contains("existing status"));
        assert!(!visible.contains("Placement"));
    }

    #[test]
    fn panel_fits_short_content_caps_overflow_and_shrinks_again() {
        // A fixed-size test host lets its child use natural height, matching the
        // fit_content_height native window's root layout without resizing a window.
        fn host(s: &Shell, cx: &mut Cx<Shell>) -> El {
            col().w_full().h_full().child(panel_view(s, cx))
        }
        fn height(rt: &rune::Runtime<Shell>, key: &str) -> f32 {
            rt.elements()
                .iter()
                .find(|e| e.key.as_deref() == Some(key))
                .unwrap()
                .rect[3]
        }
        let shell = Shell::new(Arc::new(Mutex::new(None)), "cmd+shift+m".into());
        let mut rt = rune::Runtime::new(shell, host, PANEL_SIZE, rune::Env::new(true, 1.0));
        rt.frame(0.0);
        let short = height(&rt, "monk-panel");
        assert!(short > 0.0 && short < PANEL_SIZE.1);
        assert!(
            height(&rt, "contents") > 0.0,
            "short lists must not collapse"
        );
        rt.update(|s, _| s.panel.message = Some("A long diagnostic line\n".repeat(80)));
        rt.frame(1.0);
        assert!((height(&rt, "monk-panel") - PANEL_SIZE.1).abs() < 1.0);
        assert!(height(&rt, "message") > height(&rt, "contents"));
        rt.update(|s, _| s.panel.message = None);
        rt.frame(2.0);
        assert!((height(&rt, "monk-panel") - short).abs() < 1.0);
        rt.update(|s, _| {
            s.max_panel_height = 400.0;
            s.panel.message = Some("A long diagnostic line\n".repeat(80));
        });
        rt.frame(3.0);
        assert!((height(&rt, "monk-panel") - 400.0).abs() < 1.0);
    }

    #[test]
    fn tray_toggle_dismisses_an_open_panel() {
        let mut shell = Shell::new(Arc::new(Mutex::new(None)), "cmd+shift+m".into());
        shell.panel.open();
        let mut rt = rune::Runtime::new(shell, panel_view, PANEL_SIZE, rune::Env::new(true, 1.0));
        rt.frame(0.0);
        rt.update(|s, tx| s.toggle(tx));
        assert!(!rt.state.panel.is_open());
    }

    #[test]
    fn retained_view_renders_search_retry_without_selected_progress() {
        let shell = Shell::new(Arc::new(Mutex::new(None)), "cmd+shift+m".into());
        let mut rt = rune::Runtime::new(
            shell,
            panel_view,
            PANEL_SIZE,
            rune::Env {
                system_dark: true,
                scale: 2.0,
            },
        );
        rt.frame(0.0);
        assert!(summary(&rt.state.panel).contains("totals unknown (not zero)"));
        assert!(rt.find("search").is_some());
        assert!(rt.find("selected-progress").is_none());
        assert!(rt.find("retry").is_some());
        rt.update(|s, _| s.activate(0));
        assert!(
            rt.state
                .panel
                .message
                .as_deref()
                .unwrap()
                .contains("no longer available")
        );
        assert!(
            rt.state.panel.message.as_deref().unwrap()
                != "Focus unavailable or already pending — retry"
        );
    }
}
