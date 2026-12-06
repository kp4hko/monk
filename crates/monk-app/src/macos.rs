//! Step-1 native shell, using Rune a990f2b9ad5f2644a9b69ee7c245f4829a0343c5.
//!
//! Native macOS behavior is UNVERIFIED: accessory launch, tray/menu lifetime,
//! cached panel reveal, focus dismissal, and Quit still need a native smoke test.
//! No socket runtime, global shortcut, or tray-relative placement is installed.

use std::{cell::RefCell, rc::Rc};

use rune::{
    App, AppSpec, Cx, El, Key, RunOptions, Tray, TrayEvent, TrayIcon, TrayItem, TraySpec,
    WindowOptions, WindowSpec, col, text,
};

pub fn run() -> Result<(), String> {
    // The factory runs on the event thread. Keep ownership outside it so the tray
    // survives factory return and is dropped on this same thread after the loop.
    let tray_slot = Rc::new(RefCell::new(None::<Tray>));
    let retained_tray = Rc::clone(&tray_slot);
    let result = rune::try_run_windows_with(RunOptions { accessory: true }, move |_| {
        let spec = AppSpec {
            on_key: Some(|_, event, tx| {
                match event.key {
                    Key::Escape => tx.close_window(),
                    Key::Command('q') => tx.quit(),
                    _ => return false,
                }
                true
            }),
            ..AppSpec::new("Monk", (420.0, 180.0), || (), panel_view)
        };
        let panel = App::new(spec)
            .windowless()
            .keep_running()
            .on_focus(|_, focused, tx| {
                if !focused {
                    tx.close_window();
                }
            });
        let handle = panel.handle();
        let spec = TraySpec::new("dev.monk.app", "Monk", tray_icon())
            .tooltip("Monk — Open")
            .menu(vec![
                TrayItem::action("open", "Open"),
                TrayItem::Separator,
                TrayItem::action("quit", "Quit"),
            ]);
        // A windowless app without a tray would be inaccessible. Fail loudly
        // rather than continuing as an invisible background process.
        let tray = Tray::new(spec, move |event| match event {
            TrayEvent::Activate { .. } => handle.open(),
            TrayEvent::Menu(id) => match id.as_str() {
                "open" => handle.open(),
                "quit" => handle.quit(),
                _ => {}
            },
            _ => {}
        })
        .unwrap_or_else(|error| panic!("Monk could not create its tray: {error}"));
        tray.set_accessibility_label("Monk — Open");
        *retained_tray.borrow_mut() = Some(tray);

        vec![
            WindowSpec::from_app("panel", panel)
                .configured_options(WindowOptions::launcher_panel()),
        ]
    });
    drop(tray_slot);
    result
}

fn panel_view(_: &(), _: &mut Cx<()>) -> El {
    col()
        .w_full()
        .h_full()
        .padding(20.0)
        .gap(12.0)
        .fill(rune::oklch(0.2, 0.0, 0.0))
        .child(text("Monk").color(rune::oklch(0.95, 0.0, 0.0)))
        .child(text("No sessions connected yet.").color(rune::oklch(0.75, 0.0, 0.0)))
        .child(text(monk_core::PREVIEW_NOTICE).color(rune::oklch(0.75, 0.0, 0.0)))
}

fn tray_icon() -> TrayIcon {
    const SIZE: u32 = 18;
    let mut pixels = vec![0; (SIZE * SIZE * 4) as usize];
    for y in 3..15 {
        for x in 3..15 {
            // A simple monochrome M; AppKit supplies the template tint.
            if !(5..13).contains(&x) || (y < 9 && (x == y || x == 17 - y)) {
                pixels[((y * SIZE + x) * 4 + 3) as usize] = 255;
            }
        }
    }
    TrayIcon::rgba(SIZE, SIZE, pixels).template(true)
}
