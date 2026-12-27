//! Something an agent made: a card with a live picture of it, its page, and
//! the list of all of them. It is not trusted: a page gets no cookies that
//! last and no way to reach the app but to say what was tapped, when asked.

use std::{rc::Rc, sync::Arc, time::Duration};

use comet_core::{
    artifact::{Artifact, Kind, Place},
    chat::Pic,
    serve, show,
};
use nsh_base::{MenuButtonItem, SheetEvent, input, sheet, text_view};
use nsh_core::{
    AccessibilityActionDef, GlassEffect,
    element::{AdaptiveColor, ElementRef, PanActivation, PanEvent, SignalEquals, WebNavigation, signal_with},
    prelude::*,
};

use crate::{
    pane::{self, Open},
    photo, prefs,
    settings::{group, row, square},
    store::{self, How, Shown, network},
    ui::*,
    words::t,
};

const LARGEST: u64 = 24 << 20;
/// A page at the width of a computer, and how much it is shrunk.
const DESK: (f32, f32) = (1024.0, 0.62);

/// Opens it the way the person likes.
pub fn show(from: &Open, artifact: Artifact) {
    show_as(from, artifact, prefs::now().opens);
}

fn show_as(from: &Open, artifact: Artifact, how: How) {
    dismiss_keyboard();
    store::open_window(&from.computer, &from.at, artifact, how);
}

/// Its title when a page said one, else its name; then where it is.
pub fn names(artifact: &Artifact) -> (String, String) {
    let name = artifact.name();
    match (store::title(&artifact.place), &artifact.place) {
        (Some(title), _) => (title, name),
        (None, Place::File(path)) => {
            let folder = path.rsplit('/').nth(1).unwrap_or_default().to_owned();
            (name, folder)
        }
        (None, Place::Port { .. }) => (name, t!("artifact.page")),
        (None, Place::Url(_)) => (name, t!("artifact.address")),
    }
}

pub fn glyph(artifact: &Artifact) -> Glyph {
    match (&artifact.place, artifact.kind) {
        (Place::Url(_), _) => Glyph::Link,
        (_, Kind::Page) => Glyph::Page,
        (_, Kind::Image | Kind::Video) => Glyph::Picture,
        (_, Kind::Table) => Glyph::Table,
        (_, Kind::Code | Kind::Notebook) => Glyph::Code,
        _ => Glyph::File,
    }
}

fn look(artifact: &Artifact) -> (ImageAsset, u32) {
    let glyph = glyph(artifact);
    (glyph.icon(), glyph.color())
}

/// Whether a finger on it is the page's own: a game, a map or a wide table is
/// swiped every way, and nothing around it is to move with that.
pub fn is_swiped(artifact: &Artifact) -> bool {
    match artifact.place {
        Place::Url(_) | Place::Port { .. } => true,
        Place::File(_) => serve::is_served(artifact.kind) || artifact.kind == Kind::Table,
    }
}

/// What a web view of the page itself is given.
#[derive(Clone)]
struct Web {
    view: ElementRef,
    wide: Signal<bool>,
    /// What was tapped while a note is to be made.
    tapped: Rc<dyn Fn(&str)>,
}

/// A window: what it shows, and what the header does with it.
#[derive(Clone)]
pub struct Sight {
    pub id: String,
    computer: String,
    artifact: Artifact,
    shown: Signal<Shown>,
    again: Signal<u32>,
    pub picking: Signal<bool>,
    noted: Signal<Option<String>>,
    draft: Signal<String>,
    note: ElementRef,
    web: Web,
    from: Option<Open>,
}

impl Sight {
    pub fn new(id: String, computer: String, artifact: Artifact, from: Option<Open>) -> Self {
        let shown = signal_with(Shown::Loading, SignalEquals::Never);
        let again = signal(0_u32);
        {
            let (computer, artifact) = (computer.clone(), artifact.clone());
            effect(move || {
                again.get();
                shown.set(Shown::Loading);
                let (computer, artifact) = (computer.clone(), artifact.clone());
                // Ends with this run: a later one shows its own.
                spawn(async move { shown.set(load(&computer, &artifact, LARGEST).await) });
            });
        }
        let picking = signal(false);
        let noted = signal(None::<String>);
        let note = element_ref();
        let line = note.clone();
        let tapped = Rc::new(move |what: &str| {
            // The page is not trusted: it is heard only when asked.
            if picking.get_untracked() {
                let what: String = what.lines().next().unwrap_or_default().chars().filter(|c| !c.is_control()).take(40).collect();
                noted.set(Some(what));
                line.focus();
            }
        });
        let web = Web { view: element_ref(), wide: signal(false), tapped };
        Self { id, computer, artifact, shown, again, picking, noted, draft: signal(String::new()), note, web, from }
    }

    fn is_web(&self) -> bool {
        self.shown.with(|s| matches!(s, Shown::Address(..)))
    }

    /// A note on it can be made and has somebody to go to.
    pub fn can_note(&self) -> bool {
        self.is_web() && self.from.is_some()
    }

    pub fn pick(&self, on: bool) {
        self.picking.set(on);
        if on {
            store::notice(t!("artifact.pick"));
        } else {
            self.noted.set(None);
            self.draft.set(String::new());
            dismiss_keyboard();
        }
        self.web.view.inject_java_script(format!("window.__comet&&__comet({on})"));
    }

    /// It is not in front any more.
    pub fn rest(&self) {
        if self.picking.get_untracked() {
            self.pick(false);
        }
    }

    /// Lets go of what it holds of the computer.
    pub fn stop(&self) {
        self.shown.set(Shown::Loading);
    }

    fn reload(&self) {
        self.rest();
        if self.shown.with_untracked(|s| matches!(s, Shown::Address(..))) {
            self.web.view.reload();
        } else {
            self.again.update(|n| *n += 1);
        }
    }

    fn send(&self) {
        let line = self.draft.get_untracked().trim().to_owned();
        let (Some(what), Some(from), false) = (self.noted.get_untracked(), &self.from, line.is_empty()) else { return };
        from.say(&t!("artifact.say", name = untracked(|| names(&self.artifact).0), what = what, line = line));
        self.pick(false);
        // Its answer is on the page below.
        if self.how() == How::Pop {
            store::close_window(&self.id);
        }
        let pane = from.at.pane.clone();
        store::offer(t!("artifact.sent", who = pane::agent_of(from)), "common.view", move || store::wish(&pane));
    }

    /// Shows it another way. The page is a new one there, and knows nothing
    /// of a note.
    pub fn turn(&self, how: How) {
        self.rest();
        store::set_how(&self.id, how);
    }

    fn how(&self) -> How {
        untracked(|| store::window_of(&self.id)).map_or(How::Page, |w| w.how)
    }

    fn others(&self) -> Vec<Artifact> {
        let made = self.from.as_ref().map(|f| f.talk.with(|t| t.as_ref().map(|t| t.artifacts.clone()).unwrap_or_default()));
        made.unwrap_or_default().into_iter().rev().take(20).collect()
    }

    /// Where it is, when it is a picture.
    fn picture(&self) -> Option<String> {
        match &self.artifact.place {
            Place::File(path) if self.artifact.kind == Kind::Image => Some(path.clone()),
            _ => None,
        }
    }

    /// Its part of the menu.
    pub fn items(&self) -> Vec<MenuButtonItem> {
        let mut items = vec![MenuButtonItem::new("reload", t!("artifact.reload")).icon("arrow.clockwise")];
        if self.is_web() {
            items.push(MenuButtonItem::new("wide", t!("artifact.wide")).icon("desktopcomputer").checked(self.web.wide.get()));
        }
        items.push(match &self.artifact.place {
            Place::Url(_) => MenuButtonItem::new("browser", t!("artifact.safari")).icon("safari"),
            _ => MenuButtonItem::new("copy", t!("artifact.path")).icon("doc.on.doc"),
        });
        if self.picture().is_some() {
            items.push(MenuButtonItem::new("picture", t!("common.copy_image")).icon("photo.on.rectangle"));
        }
        let others: Vec<_> = self
            .others()
            .iter()
            .enumerate()
            .map(|(at, a)| MenuButtonItem::new(format!("made {at}"), names(a).0).checked(*a == self.artifact))
            .collect();
        let how = store::window_of(&self.id).map_or(How::Page, |w| w.how);
        let ways = [
            (How::Pop, "as pop", "artifact.pop", "rectangle.portrait.on.rectangle.portrait"),
            (How::Half, "as half", "common.split_view", "rectangle.split.1x2"),
            (How::Page, "as page", "common.own_window", "macwindow"),
        ];
        let ways = ways.into_iter().filter(|(way, ..)| *way != how).map(|(_, id, name, icon)| MenuButtonItem::new(id, t!(name)).icon(icon));
        items.push(MenuButtonItem::section("", ways));
        if !others.is_empty() {
            items.push(MenuButtonItem::submenu(t!("artifact.others"), others).icon("tray.full"));
        }
        items
    }

    /// Does what was chosen there, if it was of these.
    pub fn chosen(&self, what: &str) -> bool {
        match what {
            "reload" => self.reload(),
            "as pop" => self.turn(How::Pop),
            "as half" => self.turn(How::Half),
            "as page" => self.turn(How::Page),
            "wide" => self.web.wide.update(|w| *w = !*w),
            "browser" => {
                if let Place::Url(url) = &self.artifact.place {
                    drop(open_url(url.clone()));
                }
            }
            "picture" => {
                if let Some(path) = self.picture() {
                    photo::copy(&self.computer, Pic::File(path));
                }
            }
            "copy" => {
                drop(set_clipboard_text(match &self.artifact.place {
                    Place::File(path) | Place::Url(path) => path.clone(),
                    Place::Port { port, path } => format!("http://localhost:{port}{path}"),
                }));
                store::notice(t!("artifact.copied"));
            }
            other => {
                let Some(at) = other.strip_prefix("made ").and_then(|n| n.parse::<usize>().ok()) else { return false };
                if let (Some(next), Some(from)) = (untracked(|| self.others()).get(at), &self.from) {
                    show_as(from, next.clone(), self.how());
                }
            }
        }
        true
    }

    /// What it shows, under the header, and the line for a note.
    pub fn body(&self, how: How) -> impl IntoElement + use<> {
        let (all, noting) = (self.clone(), self.clone());
        let top = move || match how {
            How::Pop => 70.0,
            How::Half => top_edge() + 50.0,
            How::Page => top_edge() + 56.0,
        };
        let ways = move || match how {
            How::Pop if keyboard_height() <= px(0.0) => safe_area().bottom.0.max(16.0) + 46.0 + 12.0,
            _ => 0.0,
        };
        // The upper part of the screen is above the keyboard.
        let above = how == How::Half;
        let low = move || match how {
            How::Half => 10.0,
            _ if keyboard_height() > px(0.0) => 10.0,
            How::Pop => safe_area().bottom.0.max(16.0),
            How::Page => safe_area().bottom.0 + 36.0,
        };
        view()
            .test_id("artifact")
            .absolute()
            .inset_0()
            .bg(PAGE)
            // The end of a page is not to lie under the two ways to keep it.
            .child(view().flex_1().mt(move || px(top())).mb(move || px(ways())).when(!above, |v| v.pb_keyboard()).child(dynamic(move || {
                let shown = all.shown;
                draw(shown.get(), &all.artifact, Some(&all.web), move |why| shown.set(Shown::Failed(why)))
            })))
            .child(
                view()
                    .absolute()
                    .left_0()
                    .right_0()
                    .bottom_0()
                    .pointer_events(PointerEvents::BoxNone)
                    .px(px(14.0))
                    .pb(move || px(low()))
                    .when(!above, |v| v.mb_keyboard())
                    .child(dynamic(move || {
                        let sight = noting.clone();
                        let send = Rc::new(move || sight.send());
                        noting.noted.with(Option::is_some).then(|| note_line(noting.noted, noting.draft, noting.note.clone(), send))
                    })),
            )
    }
}

/// Its name and what can be done with it, over the page or above the tab.
fn title_of(sight: &Sight) -> impl IntoElement + use<> {
    let (name, place) = (sight.artifact.clone(), sight.artifact.clone());
    view()
        .flex_1()
        .child(text(move || names(&name).0).number_of_lines(1).text_size(px(16.0)).font_weight(FontWeight::SEMIBOLD))
        .child(text(move || names(&place).1).number_of_lines(1).mt(px(1.0)).text_size(px(12.0)).text_color(INK2))
}

fn dots(sight: &Sight) -> impl IntoElement + use<> {
    let (items, chosen) = (sight.clone(), sight.clone());
    menu(21.0)
        .items(move || items.items())
        .accessibility_label(|| Some(t!("artifact.menu").into()))
        .on_select(move |what: &SharedString| {
            chosen.chosen(what);
        })
        .child(view().size(px(42.0)).items_center().justify_center().child(icon(DOTS, 20.0, INK)))
}

fn shut(sight: &Sight) -> impl IntoElement + use<> {
    let id = sight.id.clone();
    view()
        .size(px(42.0))
        .items_center()
        .justify_center()
        .role(AccessibilityRole::Button)
        .label(|| t!("common.close_artifact"))
        .active(|s| s.opacity(0.5))
        .on_press(move || store::close_window(&id))
        .child(icon(CLOSE, 19.0, INK))
}

fn pen(sight: &Sight) -> impl IntoElement + use<> {
    let (can, on, sight) = (sight.clone(), sight.picking, sight.clone());
    when(move || can.can_note(), move || {
        let sight = sight.clone();
        view()
            .size(px(42.0))
            .rounded(px(21.0))
            .items_center()
            .justify_center()
            .role(AccessibilityRole::Button)
            .label(|| t!("common.annotate"))
            .bg(move || if on.get() { BLUE } else { clear() })
            .on_press(move || {
                buzz();
                sight.pick(!on.get_untracked());
            })
            .child(dynamic(move || icon(PEN, 20.0, if on.get() { WHITE } else { INK })))
    })
}

fn glass() -> View {
    view().flex_row().h(px(42.0)).rounded(px(21.0)).backdrop_blur(px(20.0)).glass_effect(GlassEffect::Regular.interactive())
}

/// The one over the page: a swipe puts it away, and it can stay as half of
/// the screen or as a window. One that is swiped itself goes by its header.
pub fn pop(id: Memo<Option<String>>, sight_of: Rc<dyn Fn(&str) -> Option<Sight>>) -> impl IntoElement {
    let own = move || id.get().and_then(|id| store::window_of(&id)).is_some_and(|w| is_swiped(&w.artifact));
    sheet()
        .open(move || Some(id.with(Option::is_some)))
        .on_open_change(move |e: &SheetEvent| {
            if let (SheetEvent::OpenChange(false, _), Some(id)) = (e, id.get_untracked()) {
                store::close_window(&id);
            }
        })
        .close_on_swipe(move || !own())
        .backdrop_class("bg-black/30")
        .child(dynamic(move || {
            let sight = sight_of(&id.get()?)?;
            let drag = animated_value(0.0);
            // It only goes down.
            let down = drag.interpolate(&[0.0, 3000.0], &[0.0, 3000.0]);
            Some(tall(over(sight, drag)).bind_translate_y(&down))
        }))
}

fn over(sight: Sight, drag: AnimatedValue) -> impl IntoElement {
    let swiped = is_swiped(&sight.artifact);
    let shuts = sight.id.clone();
    let own = sight.clone();
    let stays = move |src: ImageAsset, name: &'static str, how: How| {
        let sight = own.clone();
        view()
            .flex_row()
            .items_center()
            .gap(px(7.0))
            .h(px(46.0))
            .px(px(18.0))
            .role(AccessibilityRole::Button)
            .label(move || t!(name))
            .active(|s| s.opacity(0.5))
            .on_press(move || {
                buzz();
                sight.turn(how);
            })
            .child(icon(src, 18.0, INK))
            .child(text(move || t!(name)).text_size(px(15.0)).font_weight(FontWeight::MEDIUM))
    };
    let noted = sight.noted;
    let ways = move || view()
        .flex_row()
        .items_center()
        .h(px(46.0))
        .rounded(px(23.0))
        .backdrop_blur(px(20.0))
        .glass_effect(GlassEffect::Regular)
        .bg(AdaptiveColor::new(rgba(0xFAFBFDB8), rgba(0x1C1F26B8)))
        .child(stays(HALVES, "common.split_view", How::Half))
        .child(view().w(px(1.0)).h(px(20.0)).bg(SHEET_LINE))
        .child(stays(WINDOW, "common.own_window", How::Page));
    stage()
        .overflow_hidden()
        .bg(PAGE)
        .child(sight.body(How::Pop))
        .child(when(move || noted.with(Option::is_none), move || {
            view()
                .absolute()
                .left_0()
                .right_0()
                .bottom_0()
                .items_center()
                .pb(px(safe_area().bottom.0.max(16.0)))
                .pointer_events(PointerEvents::BoxNone)
                .child(ways())
        }))
        .child(
            view()
                .test_id("artifact header")
                .absolute()
                .top_0()
                .left_0()
                .right_0()
                .h(px(70.0))
                .flex_row()
                .items_center()
                .gap(px(10.0))
                .pl(px(22.0))
                .pr(px(14.0))
                .bg(PAGE)
                .when(swiped, |v| {
                    v.pan_activation(PanActivation::vertical(px(6.0), px(24.0)))
                        .pan_values(None, Some(&drag))
                        .on_pan_end(move |e: &PanEvent| {
                            let far = e.translation.y.0;
                            if !e.cancelled && far > 0.0 && (far > win().height.0 * 0.25 || e.velocity_y >= 800.0) {
                                return store::close_window(&shuts);
                            }
                            drag.spring(0.0, spring(0.38, 1.0));
                        })
                        .child(
                            view()
                                .absolute()
                                .top(px(6.0))
                                .left_0()
                                .right_0()
                                .items_center()
                                .pointer_events(PointerEvents::None)
                                .child(view().w(px(36.0)).h(px(5.0)).rounded(px(2.5)).bg(CHEVRON)),
                        )
                })
                .child(title_of(&sight))
                .child(glass().child(pen(&sight)).child(dots(&sight)))
                .child(glass().child(shut(&sight))),
        )
}

/// How high the bar between the two parts of the screen is.
pub const SEAM: f32 = 18.0;

/// The one above the tab, as high as `high`. The bar below it is dragged:
/// to `moved`, where it came to lie.
pub fn half(sight: Sight, moved: impl Fn(f32) + 'static) -> impl IntoElement {
    let drag = animated_value(0.0);
    let moved = Rc::new(moved);
    let told = moved.clone();
    const FAR: f32 = 2000.0;
    view()
        .absolute()
        .inset_0()
        // What shows beside its round corners.
        .child(
            view().absolute().left_0().right_0().bottom_0().h(px(SEAM + 24.0)).bg(GROUND).bind_translate_y(&drag),
        )
        // The edge follows the finger: pulled down it uncovers more of the
        // page's ground, pushed up it covers the page. All else takes its
        // place once it is let go.
        .child(
            view()
                .absolute()
                .left_0()
                .right_0()
                .bottom(px(SEAM))
                .h(|| px(win().height.0))
                .rounded_b(px(22.0))
                .bg(PAGE)
                .bind_translate_y(&drag),
        )
        .child(
            view()
                .absolute()
                .top_0()
                .left_0()
                .right_0()
                .bottom(px(SEAM))
                .rounded_b(px(22.0))
                .overflow_hidden()
                .bg(PAGE)
                .child(sight.body(How::Half))
                .child(
                    view()
                        .absolute()
                        .top_0()
                        .left_0()
                        .right_0()
                        .pt(move || px(top_edge()))
                        .bg(PAGE)
                        .child(
                            view()
                                .flex_row()
                                .items_center()
                                .h(px(48.0))
                                .gap(px(8.0))
                                .pl(px(20.0))
                                .pr(px(12.0))
                                .child(title_of(&sight))
                                .child(glass().child(pen(&sight)).child(dots(&sight)).child(shut(&sight))),
                        ),
                )
                .child(
                    view()
                        .absolute()
                        .left_0()
                        .right_0()
                        .top(percentage(1.0))
                        .h(px(FAR))
                        .bg(GROUND)
                        .pointer_events(PointerEvents::None)
                        .bind_translate_y(&drag),
                ),
        )
        .child(
            view()
                .absolute()
                .left_0()
                .right_0()
                .bottom_0()
                .h(px(SEAM))
                .items_center()
                .justify_center()
                // None above it: there the page is touched, to its last line.
                .hit_slop(EdgeInsets { top: px(0.0), bottom: px(10.0), left: px(0.0), right: px(0.0) })
                .bg(GROUND)
                .bind_translate_y(&drag)
                .label(|| t!("artifact.divider"))
                .role(AccessibilityRole::Adjustable)
                .accessibility_actions(["increment", "decrement"].map(|name| AccessibilityActionDef { name: name.into(), label: None }).to_vec())
                .on_accessibility_action(move |what: &str| told(if what == "increment" { 80.0 } else { -80.0 }))
                .pan_activation(PanActivation::vertical(px(3.0), px(40.0)))
                .pan_values(None, Some(&drag))
                .on_pan_end({
                    let drag = drag.clone();
                    move |e: &PanEvent| {
                        drag.set(0.0);
                        if !e.cancelled {
                            moved(e.translation.y.0);
                        }
                    }
                })
                .child(view().w(px(44.0)).h(px(5.0)).rounded(px(2.5)).bg(CHEVRON)),
        )
}

fn note_line(noted: Signal<Option<String>>, draft: Signal<String>, field: ElementRef, send: Rc<dyn Fn()>) -> impl IntoElement {
    let what: String = noted.get_untracked().unwrap_or_default().chars().take(12).collect();
    let empty = move || draft.with(|d| d.trim().is_empty());
    let pressed = send.clone();
    let line = field.clone();
    // It is not there yet when it is asked for.
    spawn(async move {
        timer(Duration::from_millis(30)).await;
        line.focus();
    });
    view()
        .w_full()
        .flex_row()
        .items_end()
        .min_h(px(46.0))
        .rounded(px(23.0))
        .backdrop_blur(px(20.0))
        .glass_effect(GlassEffect::Regular)
        .child(
            input()
                .element_ref(&field)
                .value(move || draft.get())
                .on_change(move |t: &str| draft.set(t.to_owned()))
                .on_submit(move |_: &str| send())
                .multiline(true)
                .submit_behavior(SubmitBehavior::Submit)
                .return_key_type(ReturnKeyType::Send)
                .placeholder(move || t!("artifact.note", what = what))
                .placeholder_color(quiet_ink)
                .label(|| t!("common.annotate"))
                .flex_1()
                // A line of Chinese is higher than the system's font says, and
                // would sit low: its box is made as high, from the top.
                .self_start()
                .line_height(px(24.0))
                .max_h(px(134.0))
                .px(px(18.0))
                .pt(px(OVER))
                .pb(px(UNDER))
                .text_size(px(16.5))
                .text_color(INK),
        )
        .child(
            view()
                .size(px(36.0))
                .m(px(5.0))
                .rounded(px(18.0))
                .items_center()
                .justify_center()
                .bg(move || if empty() { FIELD } else { BLUE })
                .role(AccessibilityRole::Button)
                .label(|| t!("common.send"))
                .on_press(move || pressed())
                .child(image(SEND).size(px(18.0)).tint_color(move || if empty() { INK2 } else { WHITE })),
        )
}

async fn load(computer: &str, artifact: &Artifact, most: u64) -> Shown {
    let Some(host) = store::host(computer) else {
        return Shown::Failed("common.computer_away".into());
    };
    match artifact.place.clone() {
        Place::Url(url) => Shown::Address(url, None),
        Place::Port { port, path } => match {
            let refused = t!("artifact.refused");
            network(async move { host.forward(port, refused).await }).await
        } {
            Some(Ok(forward)) => {
                let address = format!("http://localhost:{}{path}", forward.port);
                Shown::Address(address, Some(Arc::new(forward)))
            }
            _ => Shown::Failed("artifact.port".into()),
        },
        // The web view shows it, with what lies beside it.
        Place::File(path) if serve::is_served(artifact.kind) => {
            match network(async move { host.serve(&path).await }).await {
                Some(Ok((forward, address))) => Shown::Address(address, Some(Arc::new(forward))),
                Some(Err(comet_core::Fault::Remote(_))) => Shown::Failed("artifact.gone".into()),
                _ => Shown::Failed("artifact.lost".into()),
            }
        }
        Place::File(path) => match network(async move { host.read_file(&path, most).await }).await {
            Some(Ok(bytes)) => Shown::Bytes(Arc::new(bytes)),
            Some(Err(comet_core::Fault::Remote(why))) if why.contains("large") => Shown::Failed("artifact.large".into()),
            Some(Err(comet_core::Fault::Remote(_))) => Shown::Failed("artifact.gone".into()),
            _ => Shown::Failed("artifact.lost".into()),
        },
    }
}

/// `web` is there for the page itself, not for its picture.
fn draw(shown: Shown, artifact: &Artifact, web: Option<&Web>, failed: impl Fn(SharedString) + 'static) -> AnyElement {
    let bytes = match shown {
        Shown::Loading => return message("artifact.opening").into_element(),
        Shown::Failed(why) => return message(why).into_element(),
        Shown::Address(address, forward) => {
            // The port stays open as long as the page.
            cleanup(move || drop(forward));
            let (place, kind) = (artifact.place.clone(), artifact.kind);
            let trouble = match place {
                Place::File(_) => "artifact.failed.file",
                Place::Port { .. } => "artifact.failed.port",
                Place::Url(_) => "artifact.failed.page",
            };
            let loaded = stored(false);
            let view = canvas(web_view(address))
                .on_load(move |e: &WebNavigation| {
                    // Only the first page is the thing itself.
                    if !loaded.with(|l| std::mem::replace(l, true)) && kind == Kind::Page {
                        store::set_title(&place, e.title.trim());
                    }
                })
                .on_error(move |_: &str| {
                    if !loaded.get() {
                        failed(trouble.into());
                    }
                });
            return match web {
                Some(web) => framed(view, web),
                None => view.scrollable(false).into_element(),
            };
        }
        Shown::Bytes(bytes) => bytes,
    };
    let words = || String::from_utf8_lossy(&bytes).into_owned();
    match artifact.kind {
        Kind::Markdown => reading(words()),
        Kind::Notebook => match show::notebook(&bytes) {
            Some(text) => reading(text),
            None => message("artifact.failed.notebook").into_element(),
        },
        Kind::Table => canvas(web_view_html(show::table(&words(), &t!("artifact.rows", n = show::ROWS)), None)).into_element(),
        Kind::Code => {
            let mut body = words();
            // A picture shows no more than its first lines.
            let most = if web.is_some() { 200_000 } else { 4_000 };
            if body.len() > most {
                let cut = (0..=most).rev().find(|at| body.is_char_boundary(*at)).unwrap_or(0);
                body.truncate(cut);
                body.push_str(&format!("\n{}", t!("artifact.cut")));
            }
            scroll()
                .flex_1()
                .child(
                    text(body)
                        .font_family("Menlo")
                        .text_size(px(12.5))
                        .line_height(px(19.0))
                        .p(px(18.0))
                        .pb(px(100.0))
                        .select_text(),
                )
                .into_element()
        }
        _ => message("artifact.no_kind").into_element(),
    }
}

/// The page, at the phone's width or at a computer's, to be pushed sideways.
fn framed(view_of: WebView, web: &Web) -> AnyElement {
    let (wide, tapped) = (web.wide, web.tapped.clone());
    let high = signal(win().height.0 - top_edge() - 58.0);
    let factor = move || if wide.get() { DESK.1 } else { 1.0 };
    let broad = signal(room());
    let across = move || if wide.get() { DESK.0 } else { broad.get() };
    scroll()
        .horizontal()
        .scrollable(move || wide.get())
        .flex_1()
        .on_layout(move |at: &Bounds<Points>| {
            high.set(at.size.height.0);
            broad.set(at.size.width.0);
        })
        .child(
            view().h_full().w(move || px(across() * factor())).child(
                view_of
                    .element_ref(&web.view)
                    .on_message(move |what: &str| tapped(what))
                    .absolute()
                    .top_0()
                    .left_0()
                    .w(move || px(across()))
                    .h(move || px(high.get() / factor()))
                    .origin_top_left()
                    .scale(factor),
            ),
        )
        .into_element()
}

/// The page paints on what a browser would give it: white, or dark when it
/// says it can be. The view itself has no color, and the app's would show.
/// `__comet(true)` makes the next taps choose something in the page.
fn canvas(web: WebView) -> WebView {
    web.incognito(true).flex_1().bg(white()).injected_java_script_before_content(
        include_str!("page.js"),
    )
}

fn reading(markdown: String) -> AnyElement {
    scroll()
        .flex_1()
        .child(
            text_view()
                .markdown(markdown)
                .selectable(true)
                .p(px(20.0))
                .pb(px(100.0))
                .text_size(px(17.0))
                .text_color(INK),
        )
        .into_element()
}

fn message(key: impl Into<SharedString>) -> impl IntoElement {
    let key: SharedString = key.into();
    view()
        .flex_1()
        .items_center()
        .justify_center()
        .p(px(40.0))
        .child(text(move || t!(&key, device = device())).text_center().text_color(INK2))
}

/// All of a pane's, in a sheet, with a line to open anything else.
pub fn files(current: Signal<Option<Open>>) -> impl IntoElement {
    let on = computed(move || current.with(|c| c.as_ref().is_some_and(|c| c.files.get())));
    let close = move || {
        if let Some(open) = current.get_untracked() {
            open.files.set(false);
        }
    };
    sheet()
        .open(move || Some(on.get()))
        .on_open_change(move |e: &SheetEvent| {
            if let SheetEvent::OpenChange(false, _) = e {
                close();
            }
        })
        .close_on_swipe(true)
        .backdrop_class("bg-black/30")
        .child(dynamic(move || {
            let open = on.get().then(|| current.get_untracked()).flatten()?;
            Some(tall(inside(open, close)))
        }))
}

fn inside(open: Open, close: impl Fn() + Copy + 'static) -> impl IntoElement {
    let talk = open.talk;
    let made = computed(move || talk.with(|t| t.as_ref().map(|t| t.artifacts.clone()).unwrap_or_default()));
    let asked = signal(String::new());
    let to = Rc::new(move |artifact: Artifact| {
        close();
        let open = open.clone();
        // The sheet goes first: it would lie over the page.
        store::owned(async move {
            timer(Duration::from_millis(280)).await;
            show(&open, artifact);
        });
    });
    let typed = {
        let to = to.clone();
        move |line: &str| match Artifact::parse(line, "~") {
            Some(artifact) => to(artifact),
            None => store::notice(t!("artifact.no_address")),
        }
    };
    stage()
        .overflow_hidden()
        .child(
            scroll().flex_1().keyboard_dismiss_mode(KeyboardDismissMode::OnDrag).child(
                view().pt(px(88.0)).pb(px(120.0)).px(px(16.0)).child(dynamic(move || {
                    let (web, files): (Vec<_>, Vec<_>) = made
                        .get()
                        .into_iter()
                        .rev()
                        .partition(|a| a.kind == Kind::Page);
                    if web.is_empty() && files.is_empty() {
                        return view()
                            .items_center()
                            .pt(px(80.0))
                            .px(px(30.0))
                            .gap(px(6.0))
                            .child(text(|| t!("artifact.none")).text_size(px(18.0)).font_weight(FontWeight::SEMIBOLD))
                            .child(
                                text(|| t!("artifact.none.more"))
                                    .text_center()
                                    .text_size(px(15.0))
                                    .text_color(INK2),
                            )
                            .into_element();
                    }
                    let part = |name: &'static str, some: Vec<Artifact>| {
                        (!some.is_empty()).then(|| {
                            let rows: Vec<_> =
                                some.into_iter().enumerate().map(|(at, a)| entry(a, at > 0, to.clone())).collect();
                            view()
                                .child(
                                    text(move || t!(name))
                                        .ml(px(18.0))
                                        .mb(px(8.0))
                                        .text_size(px(13.0))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(INK2),
                                )
                                .child(group(rows))
                        })
                    };
                    view().child(part("artifact.pages", web)).child(part("artifact.files", files)).into_element()
                })),
            ),
        )
        .child(
            view().absolute().inset_0().pointer_events(PointerEvents::BoxNone).pb_keyboard().justify_end().child(
                view()
                    .mx(px(28.0))
                    .mb(px((safe_area().bottom.0 - 3.0).max(14.0)))
                    .h(px(48.0))
                    .rounded(px(24.0))
                    .flex_row()
                    .items_center()
                    .gap(px(10.0))
                    .px(px(17.0))
                    .backdrop_blur(px(20.0))
                    .glass_effect(GlassEffect::Regular)
                    .child(icon(LINK, 19.0, INK2))
                    .child(
                        input()
                            .value(move || asked.get())
                            .on_change(move |t: &str| asked.set(t.to_owned()))
                            .on_submit(typed)
                            .return_key_type(ReturnKeyType::Go)
                            .auto_capitalize(AutoCapitalize::None)
                            .auto_correct(false)
                            .placeholder(|| t!("artifact.any"))
                            .placeholder_color(quiet_ink)
                            .label(|| t!("artifact.any.open"))
                            .flex_1()
                            .h(px(48.0))
                            .text_size(px(17.0))
                            .text_color(INK),
                    ),
            ),
        )
        .child(
            view()
                .absolute()
                .top_0()
                .left_0()
                .right_0()
                .h(px(78.0))
                .items_center()
                .justify_center()
                .bg_linear_to_b()
                .gradient_from(SHEET)
                .gradient_via(SHEET)
                .gradient_via_position(Percentage(0.7))
                .gradient_to(nsh_core::element::AdaptiveColor::new(rgba(0xE8EAEE00), rgba(0x1C1C1E00)))
                .child(text(|| t!("common.all_artifacts")).text_size(px(18.0)).font_weight(FontWeight::SEMIBOLD))
                .child(round(CLOSE, "common.close", close).absolute().top(px(16.0)).right(px(16.0)).size(px(45.0))),
        )
}

fn entry(artifact: Artifact, line: bool, to: Rc<dyn Fn(Artifact)>) -> impl IntoElement {
    let (src, back) = look(&artifact);
    let (name, place) = names(&artifact);
    row(line.then_some(62.0))
        .min_h(px(60.0))
        .role(AccessibilityRole::Button)
        .active(|s| s.bg(PRESSED))
        .on_press(move || to(artifact.clone()))
        .child(square(src, back, back))
        .child(
            view()
                .flex_1()
                .child(text(name).number_of_lines(1).text_size(px(16.0)))
                .child(text(place).number_of_lines(1).mt(px(1.0)).text_size(px(13.0)).text_color(INK2)),
        )
        .child(icon(NEXT, 14.0, CHEVRON))
}
