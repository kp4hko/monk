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
    panel::{Panel, health_copy},
    placement::{PANEL_SIZE, place_panel, valid_scale},
    worker::{Config, Worker},
};
use monk_core::{Health, SessionView};
use rune::{
    App, AppHandle, AppSpec, Color, Cx, Display, DisplayTarget, El, Key, KeyEvent,
    OverlayPlacement, RunOptions, ScrollSpec, TextEdit, Tray, TrayEvent, TrayIcon, TrayItem,
    TraySpec, Tx, WindowOptions, WindowSpec, col, row, text, text_input,
};

type TraySlot = Arc<Mutex<Option<Tray>>>;

struct Shell {
    panel: Panel,
    edit: TextEdit,
    password: TextEdit,
    worker: Option<Worker>,
    me: Option<AppHandle<Shell>>,
    tray: TraySlot,
    shortcut: String,
    shortcut_error: Option<String>,
    placement_notice: String,
    tray_copy: String,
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
            me: None,
            tray,
            shortcut,
            shortcut_error: None,
            placement_notice: String::new(),
            tray_copy: String::new(),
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
            self.placement_notice = if anchored.is_some() {
                "Positioned below the menu-bar item".into()
            } else {
                "Placement fallback: primary display (not keyboard-active display)".into()
            };
            me.open();
        } else {
            self.placement_notice =
                "No display geometry available; native default placement".into();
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
        self.panel.message = Some(if self.panel.target(index).is_some() {
            "Exact-surface focus is not implemented (step 6)".into()
        } else {
            "Target is no longer available or cannot be safely activated. Reopen to refresh targets.".into()
        });
        // Intentionally no focus RPC, acknowledgement, success indication, or dismissal.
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
        let app = App::new(spec).windowless().keep_running();
        let handle = app.handle();
        let callbacks = handle.clone();
        let tray_spec = TraySpec::new("dev.monk.app", "Monk", tray_icon())
            .tooltip("Monk — connecting")
            .menu(vec![
                TrayItem::action("open", "Open Monk"),
                TrayItem::action("retry", "Retry connection"),
                TrayItem::Separator,
                TrayItem::action("quit", "Quit Monk"),
            ]);
        // Rune requires Send+Sync callbacks; only enqueue short main-thread updates.
        let tray = match Tray::new(tray_spec, move |event| match event {
            TrayEvent::Activate { .. } => callbacks.update(|s, _| s.reveal()),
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
        tray.set_title("?");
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
            let v = &s.panel.view;
            let unknown = s.panel.health != Health::Connected || !v.all_discovered_current;
            tray.set_title(format!(
                "{} · {}{}",
                v.known_needs_you,
                v.known_working,
                if unknown { " ?" } else { "" }
            ));
            tray.set_tooltip(&accessible);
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

fn panel_view(s: &Shell, _: &mut Cx<Shell>) -> El {
    let ink = Color::WHITE;
    let muted = Color::WHITE.alpha(0.72);
    let line = |value: String| text(value).w_full().min_w(0.0).wrap_anywhere().color(muted);
    let field = text_input(&s.edit, rune::tok::type_::BODY.lh(26.0))
        .key("search")
        .label("Search sessions")
        .single_line()
        .w_full()
        .color(ink)
        .placeholder("Search sessions", muted)
        .on_edit(|s: &mut Shell| &mut s.edit)
        .on_input_change(|s: &mut Shell, _| s.panel.search(s.edit.text.clone()))
        .on_input_key(shell_key)
        .on_submit(|s: &mut Shell, _| s.activate(s.panel.selected));
    let mut body = col().w_full().gap(8.0).child(line(summary(&s.panel)));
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
        body = body.child(line(format!("Source {} / {} — {} · {} current / {} unknown / {} stale · complete snapshot: {} · reported text: {}",
            source.runtime.runtime.0, source.runtime.boot.0, health_copy(source.health),
            source.current, source.unknown, source.stale, source.capabilities.complete_snapshot,
            source.capabilities.reported_text)));
    }
    if s.panel.view.sources.is_empty() {
        body = body.child(line(
            "No source inventory yet; counts are not proof of no sessions.".into(),
        ));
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
            "No discovered sessions. Coverage may still be unknown.".into()
        } else {
            "No matching sessions.".into()
        }));
    }
    for (index, (key, session)) in rows.into_iter().enumerate() {
        let label = match session {
            Some(ref session) => session_label(session),
            None => format!("{} — no longer available", key.surface.0),
        };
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
                .focusable(true)
                .w_full()
                .min_w(0.0)
                .gap(4.0)
                .padding(8.0)
                .radius(6.0)
                .fill(if index == s.panel.selected {
                    rune::oklch(0.36, 0.06, 260.0)
                } else {
                    Color::TRANSPARENT
                })
                .child(line(format!("{}  {label}", index + 1)).color(ink))
                .child(line(match session.as_ref() {
                    Some(session) => format!(
                        "Progress: {}{}",
                        progress(session.progress),
                        last_known(session)
                    ),
                    None => "Unavailable".into(),
                }))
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
    if let Some(session) = s.panel.selected_session() {
        body = body.child(line(format!("Details — surface {} · {:?} · {:?} · {:?}",
            session.terminal.surface.0, session.terminal.incarnation, session.coverage, session.health)))
            .child(line(format!("Child states: {:?}; exact route capability: {}; replacement safe: {}; acknowledgement supported: {}",
                session.child_state_counts, session.exact_terminal_focus,
                session.replacement_safe_focus, session.acknowledgement_supported)));
        if session.records.is_empty() {
            body = body.child(line(
                if session.coverage == monk_core::Coverage::Current
                    && session.health == Health::Connected
                {
                    "No reported records (confirmed empty).".into()
                } else {
                    "No current record knowledge (not confirmed empty).".into()
                },
            ));
        }
        for record in &session.records {
            let r = &record.record.reported;
            body = body
                .child(line(format!(
                    "Record {} — progress: {}{}",
                    if r.id.0.is_empty() { "(root)" } else { &r.id.0 },
                    progress(r.progress),
                    last_known(session)
                )))
                .child(line(format!(
                    "{} · {:?} · kind {} · parent {} · seq {} · attention generation {}{}",
                    if r.id.0.is_empty() { "(root)" } else { &r.id.0 },
                    r.state,
                    r.kind.as_deref().unwrap_or("unknown"),
                    record
                        .parent
                        .as_ref()
                        .map(|id| if id.0.is_empty() { "(root)" } else { &id.0 })
                        .unwrap_or("none"),
                    r.updated_seq,
                    record.record.attention.generation,
                    if session.coverage != monk_core::Coverage::Current
                        || session.health != Health::Connected
                    {
                        " — LAST KNOWN, not current"
                    } else {
                        ""
                    }
                )));
        }
    }
    col()
        .key("monk-panel")
        .role("dialog")
        .label("Monk session launcher")
        .w_full()
        .h_full()
        .min_h(0.0)
        .padding(16.0)
        .gap(10.0)
        .fill(rune::oklch(0.2, 0.0, 0.0))
        .child(line(format!("Monk — {}", health_copy(s.panel.health))).color(ink))
        .child(field)
        .child(
            line(match s.panel.selected_session() {
                Some(session) => format!(
                    "Selected progress: {}{}",
                    progress(session.progress),
                    last_known(session)
                ),
                None => "Selected progress: unavailable — select a session".into(),
            })
            .key("selected-progress")
            .color(ink),
        )
        .child(
            col()
                .key("contents")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(body),
        )
        .child(
            row()
                .role("button")
                .label("Retry source connection")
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
        .child(line(s.placement_notice.clone()))
        .child(line(monk_core::PREVIEW_NOTICE.into()))
}

fn session_label(s: &SessionView) -> String {
    format!(
        "{} / {} / {} — {} · {:?}{}",
        s.labels.window,
        s.labels.workspace,
        if s.labels.terminal.is_empty() {
            &s.terminal.surface.0
        } else {
            &s.labels.terminal
        },
        match s.section {
            monk_core::Section::NeedsYou => "Needs You",
            monk_core::Section::Working => "Working",
            monk_core::Section::OtherKnown => "Other known states",
            monk_core::Section::StatusUnknown => "Status Unknown",
        },
        s.summary,
        if s.coverage != monk_core::Coverage::Current || s.health != Health::Connected {
            " (last known / status unknown)"
        } else {
            ""
        }
    )
}

fn last_known(session: &SessionView) -> &'static str {
    if session.coverage != monk_core::Coverage::Current || session.health != Health::Connected {
        " — last known / status unknown"
    } else {
        ""
    }
}

fn progress(value: Option<f64>) -> String {
    value
        .map(|p| format!("{:.0}%", p * 100.0))
        .unwrap_or_else(|| "unknown".into())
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

fn tray_icon() -> TrayIcon {
    const SIZE: u32 = 18;
    let mut pixels = vec![0; (SIZE * SIZE * 4) as usize];
    for y in 3..15 {
        for x in 3..15 {
            if !(5..13).contains(&x) || (y < 9 && (x == y || x == 17 - y)) {
                pixels[((y * SIZE + x) * 4 + 3) as usize] = 255;
            }
        }
    }
    TrayIcon::rgba(SIZE, SIZE, pixels).template(true)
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
    fn unknown_progress_is_not_zero() {
        assert_eq!(progress(None), "unknown");
        assert_eq!(progress(Some(0.0)), "0%");
    }

    #[test]
    fn valid_activation_explicitly_stops_before_step_six() {
        use monk_core::{Coverage, Incarnation, Labels, RuntimeKey, Section, Summary, TerminalKey};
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
            Some("Exact-surface focus is not implemented (step 6)")
        );
        assert!(shell.panel.selected_session().is_some());
    }

    #[test]
    fn retained_view_renders_search_retry_and_explicit_unknown_coverage() {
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
        assert!(rt.find("selected-progress").is_some());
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
                != "Exact-surface focus is not implemented (step 6)"
        );
    }
}
