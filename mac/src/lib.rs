//! Comet on the computer: it lives in the menu bar and lets paired phones in.

mod here;
mod panel;

use nsh_core::{
    desktop::{SizeToContent, WindowAttributes, WindowKind, WindowPosition},
    element::desktop::{MenuItem, WindowRef, displays, on_app_quit, open_window, quit, set_tray, tray, window},
    prelude::*,
};

const TRAY: ImageAsset = asset!("tray.svg");

#[native_module("comet/mac")]
fn native(registry: &mut Registry) {
    // Nothing of the app has begun yet.
    comet_host::desk::hold();
    comet_host::widen();
    registry.register::<App>();
    registry.assets(assets!());
}

#[component]
pub fn App() -> impl IntoElement {
    let here = here::Here::start();
    nsh_app_comet::speak();
    // Windows that got the shape of a phone do not keep it.
    on_app_quit(|| async { comet_host::desk::restore() });
    // The client's connections stay when its window or the panel closes.
    let (root, begun) = (Owner::current(), stored(false));
    let connect = move || {
        root.run(|| {
            if !begun.with(|b| std::mem::replace(b, true)) {
                // Tests leave the terminals of whoever runs them alone.
                let door = here::DEMO.is_none().then_some(comet_host::shell::here as fn() -> _);
                nsh_app_comet::begin_on_mac(here.key(), door);
            }
            // With its window it is an app as any other; without, it is back
            // in the menu bar alone.
            let _ = open_window(nsh_app_comet::mac_window().id("client").restore_bounds(true).content(|| {
                if here::DEMO.is_none() {
                    comet_host::dock::show(true);
                    cleanup(|| comet_host::dock::show(false));
                }
                nsh_app_comet::client()
            }));
        });
    };
    spawn(async move {
        loop {
            if nsh_app_comet::opened(&next_url_scheme_open().await) {
                connect();
            }
        }
    });
    let show = move |icon: Option<Bounds<Points>>| {
        let _ = open(here, icon, connect);
    };
    effect(move || {
        let watched = here.state.with(|s| s.watching.is_some());
        set_tray(
            tray()
                .icon(TRAY)
                .tooltip(if watched { t!("app.watched") } else { "Comet".into() })
                .title(watched.then(|| nsh_core::desktop::TrayTitleRun::new("●").color(rgb(0x33C058))))
                .on_click(move |e| show(e.bounds))
                .menu(watched.then(|| MenuItem::new(t!("common.end_control")).on_select(move || here.end())).into_iter().chain([
                    MenuItem::new(t!("common.open_comet")).on_select(move || show(None)),
                    MenuItem::new(t!("app.terminal")).on_select(connect),
                    MenuItem::separator(),
                    MenuItem::new(t!("app.quit")).on_select(quit),
                ])),
        );
    });
    if here::DEMO.is_some() {
        // Tests have no menu bar to click.
        return window()
            .id("main")
            .default_size(size(px(panel::WIDE), px(520.0)))
            .content(move || {
                #[cfg(debug_assertions)]
                nsh_app_comet::unseen();
                view().flex_1().items_center().child(panel::panel(here, connect))
            })
            .into_element();
    }
    // The first time there is something to do at once.
    if here.state.with_untracked(|s| s.phones.is_empty()) {
        show(None);
    }
    view().into_element()
}

/// The panel under the icon.
fn open(here: here::Here, icon: Option<Bounds<Points>>, connect: impl Fn() + Copy + 'static) -> Option<WindowRef> {
    let all = displays();
    let inside = |b: &Bounds<Points>, p: Point<Points>| {
        p.x >= b.origin.x && p.x < b.origin.x + b.size.width && p.y >= b.origin.y && p.y < b.origin.y + b.size.height
    };
    let screen = icon
        .and_then(|i| all.iter().find(|d| inside(&d.bounds, i.origin)))
        .or_else(|| all.iter().find(|d| d.primary))
        .or(all.first())?;
    let area = screen.visible_bounds;
    let (left, right) = (area.origin.x + px(8.0), area.origin.x + area.size.width - px(panel::WIDE + 8.0));
    let x = icon.map_or(right, |i| i.origin.x + i.size.width / 2.0 - px(panel::WIDE / 2.0));
    let at = point(x.max(left).min(right), area.origin.y + px(6.0));
    let mut look = WindowAttributes::default();
    look.transparent = Some(true);
    look.size_to_content = Some(SizeToContent::Height);
    open_window(
        window()
            .id("panel")
            .kind(WindowKind::Popup)
            .title("Comet")
            .default_size(size(px(panel::WIDE), px(400.0)))
            .default_position(WindowPosition::At(at))
            .attributes(look)
            .content(move || panel::panel(here, connect)),
    )
}
