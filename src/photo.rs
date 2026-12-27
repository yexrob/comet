//! Pictures in a conversation, and those about to be sent.

use std::{cell::RefCell, rc::Rc};

use comet_core::{
    artifact::{Artifact, Kind},
    chat::Pic,
};
use base64::Engine;
use nsh_base::{MenuButtonItem, context_menu};
use nsh_core::{
    element::desktop::{MenuItem, popup_menu},
    geometry::DevicePixels,
    platform::Os,
    prelude::*,
};

use crate::{
    artifact,
    carry::{Carry, Going},
    pane::Open,
    store::{self, network},
    ui::*,
    words::t,
};

/// The largest that is fetched to be shown small.
const LARGEST: u64 = 16 << 20;
/// The largest that is fetched to be copied.
const MOST: u64 = 24 << 20;
/// Bytes of pictures that are kept for when they are scrolled to again.
const KEPT: usize = 48 << 20;

/// A picture, or another file, that is on the computer already and goes with the next message.
#[derive(Clone, PartialEq)]
pub struct Sent {
    /// Those pasted later have a higher one.
    pub id: u64,
    pub path: String,
    pub name: String,
    pub size: usize,
    /// Of a picture.
    pub data: Option<SharedString>,
}

/// The bytes as an address a picture can be shown from.
pub fn address(bytes: &[u8]) -> SharedString {
    let kind = format_of(bytes).unwrap_or("png");
    format!("data:image/{kind};base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes)).into()
}

pub fn format_of(bytes: &[u8]) -> Option<&'static str> {
    Some(match bytes {
        [0x89, b'P', b'N', b'G', ..] => "png",
        [0xff, 0xd8, ..] => "jpeg",
        [b'G', b'I', b'F', ..] => "gif",
        [b'R', b'I', b'F', b'F', ..] => "webp",
        [_, _, _, _, b'f', b't', b'y', b'p', ..] => "heic",
        _ => return None,
    })
}

/// The same picture, turned as it shows, with no side longer than `side`, as
/// a JPEG.
pub fn smaller(bytes: &[u8], side: i32) -> Option<Vec<u8>> {
    use objc2_core_foundation::{CFData, CFDictionary, CFMutableData, CFNumber, CFString, CFType, kCFBooleanTrue};
    use objc2_image_io::{
        CGImageDestination, CGImageSource, kCGImageDestinationLossyCompressionQuality,
        kCGImageSourceCreateThumbnailFromImageAlways, kCGImageSourceCreateThumbnailWithTransform,
        kCGImageSourceThumbnailMaxPixelSize,
    };
    let (side, fine) = (CFNumber::new_i32(side), CFNumber::new_f64(0.85));
    // SAFETY: the keys are ImageIO's own, each with the type it asks for,
    // and every object outlives the call it is given to.
    unsafe {
        let yes: &CFType = kCFBooleanTrue?;
        let how = CFDictionary::<CFString, CFType>::from_slices(
            &[kCGImageSourceCreateThumbnailFromImageAlways, kCGImageSourceCreateThumbnailWithTransform, kCGImageSourceThumbnailMaxPixelSize],
            &[yes, yes, &side],
        );
        let source = CGImageSource::with_data(&CFData::from_bytes(bytes), None)?;
        let small = source.thumbnail_at_index(0, Some(how.as_opaque()))?;
        let out = CFMutableData::new(None, 0)?;
        let to = CGImageDestination::with_data(&out, &CFString::from_static_str("public.jpeg"), 1, None)?;
        let how = CFDictionary::<CFString, CFType>::from_slices(&[kCGImageDestinationLossyCompressionQuality], &[&fine]);
        to.add_image(&small, Some(how.as_opaque()));
        to.finalize().then(|| out.to_vec())
    }
}

/// Copies a picture, to be pasted anywhere on this device.
pub fn copy(computer: &str, pic: Pic) {
    let key = (computer.to_owned(), pic);
    let give = |data: SharedString| {
        // Those that other apps here take.
        let kinds = if on_mac() { &["png", "jpeg", "gif", "webp"][..] } else { &["png", "jpeg", "gif"] };
        if !kinds.iter().any(|k| data.starts_with(&format!("data:image/{k};"))) {
            return store::notice(t!("picture.no_copy"));
        }
        set_clipboard_image(data.to_string());
        buzz();
        store::notice(t!("picture.copied"));
    };
    if let Some(data) = known(&key) {
        return give(data);
    }
    let Some(host) = store::host(computer) else { return store::notice(t!("common.computer_away")) };
    store::owned(async move {
        let pic = key.1.clone();
        match network(async move { host.picture(&pic, MOST).await }).await {
            Some(Ok(bytes)) if format_of(&bytes).is_none() => store::notice(t!("picture.no_copy")),
            Some(Ok(bytes)) => give(address(&bytes)),
            _ => store::notice(t!("picture.not_copied")),
        }
    });
}

type Known = Vec<((String, Pic), SharedString)>;

thread_local! {
    /// The one seen last is last.
    static KNOWN: RefCell<Known> = const { RefCell::new(Vec::new()) };
}

fn known(key: &(String, Pic)) -> Option<SharedString> {
    KNOWN.with_borrow_mut(|all| {
        let at = all.iter().position(|(k, _)| k == key)?;
        let one = all.remove(at);
        all.push(one);
        all.last().map(|(_, data)| data.clone())
    })
}

pub fn keep(computer: &str, pic: Pic, data: SharedString) {
    KNOWN.with_borrow_mut(|all| {
        all.push(((computer.to_owned(), pic), data));
        let mut size: usize = all.iter().map(|(_, d)| d.len()).sum();
        while size > KEPT && all.len() > 1 {
            size -= all.remove(0).1.len();
        }
    });
}

/// One picture in its own shape, several as squares.
pub fn photos(open: &Open, pics: &[Pic], end: bool) -> impl IntoElement + use<> {
    let seen: Vec<Pic> = pics.iter().filter(|p| matches!(p, Pic::File(_) | Pic::Kept { .. })).cloned().collect();
    let unseen = pics.iter().filter(|p| **p == Pic::Unseen).count();
    let others: Vec<_> = pics
        .iter()
        .filter_map(|p| match p {
            Pic::Other(path) => Some(other(open, path)),
            _ => None,
        })
        .collect();
    let one = seen.len() == 1;
    let tiles: Vec<_> = seen.into_iter().map(|pic| tile(open, pic, one)).collect();
    view()
        .gap(px(6.0))
        .when(end, |v| v.items_end())
        .child((!tiles.is_empty()).then(|| {
            view().flex_row().flex_wrap().gap(px(6.0)).when(end, |v| v.justify_end()).child(tiles)
        }))
        .child(others)
        .child((unseen > 0).then(|| text(move || crate::words::count("picture.unseen", unseen)).text_size(px(13.0)).text_color(INK2)))
}

/// A file by its name; a tap opens it.
fn other(open: &Open, path: &str) -> impl IntoElement + use<> {
    let (from, file) = (open.clone(), Artifact::file(path, ""));
    let name = path.rsplit('/').next().unwrap_or_default().to_owned();
    let kind = name.clone();
    slip(&name, move || kind_of(&kind))
        .bg(WELL)
        .role(AccessibilityRole::Button)
        .label(move || t!("picture.open", name = name))
        .active(|s| s.opacity(0.75))
        .on_press(move || artifact::show(&from, file.clone()))
}

/// `PDF`, `XLSX`; what it is called when it has no ending.
fn kind_of(name: &str) -> String {
    match name.rsplit_once('.') {
        Some((_, end)) if !end.is_empty() && end.len() <= 6 => end.to_uppercase(),
        _ => t!("common.file"),
    }
}

/// How a file that is no picture looks: its sign, its name, and a word more.
fn slip(name: &str, more: impl IntoReactive<SharedString>) -> View {
    let glyph = artifact::glyph(&Artifact::file(name, ""));
    view()
        .flex_row()
        .items_center()
        .gap(px(10.0))
        .h(px(64.0))
        .w(px(200.0))
        .pl(px(12.0))
        .pr(px(14.0))
        .rounded(px(14.0))
        .child(
            view()
                .size(px(36.0))
                .rounded(px(10.0))
                .items_center()
                .justify_center()
                .bg(rgb(glyph.color()))
                .child(image(glyph.icon()).size(px(20.0)).tint_color(white())),
        )
        .child(
            view()
                .flex_1()
                .child(text(name.to_owned()).number_of_lines(1).text_size(px(14.5)).font_weight(FontWeight::MEDIUM))
                .child(text(more).number_of_lines(1).mt(px(1.0)).text_size(px(12.5)).text_color(INK2)),
        )
}

fn size_of(bytes: usize) -> String {
    match bytes {
        0..1024 => format!("{bytes} B"),
        1024..1_048_576 => format!("{} KB", bytes / 1024),
        _ => format!("{:.1} MB", bytes as f32 / 1_048_576.0),
    }
}

/// Whether a file that was picked can be shown as a picture.
pub fn is_picture(name: &str, mime: &str) -> bool {
    mime.starts_with("image/") && !mime.contains("svg") || Kind::of(name) == Kind::Image
}

fn tile(open: &Open, pic: Pic, alone: bool) -> impl IntoElement + use<> {
    let key = (open.computer.clone(), pic.clone());
    let shown = signal(known(&key));
    let failed = signal(false);
    let shape = signal(None::<(f32, f32)>);
    if shown.with_untracked(Option::is_none) {
        spawn(async move {
            let got = match store::host(&key.0) {
                Some(host) => {
                    let pic = key.1.clone();
                    network(async move { host.picture(&pic, LARGEST).await }).await
                }
                None => None,
            };
            match got {
                Some(Ok(bytes)) => {
                    let data = address(&bytes);
                    keep(&key.0, key.1, data.clone());
                    shown.set(Some(data));
                }
                _ => failed.set(true),
            }
        });
    }
    let size = move || match (alone, shape.get()) {
        (false, _) => (92.0, 92.0),
        (true, None) => (200.0, 140.0),
        // As large as fits, but nothing is made larger than it is.
        (true, Some((w, h))) => {
            let by = (240.0 / w).min(260.0 / h).min(1.0);
            ((w * by).max(60.0), (h * by).max(44.0))
        }
    };
    let from = open.clone();
    let look = {
        let pic = pic.clone();
        Rc::new(move || {
            let (from, pic) = (from.clone(), pic.clone());
            spawn(async move {
                let Some(host) = store::host(&from.computer) else { return store::notice(t!("common.computer_away")) };
                match network(async move { host.picture_file(&pic).await }).await {
                    Some(Ok(path)) => artifact::show(&from, Artifact::file(&path, "")),
                    _ => store::notice(t!("picture.gone")),
                }
            });
        })
    };
    let (opens, computer) = (look.clone(), open.computer.clone());
    let tile = view()
        .w(move || px(size().0))
        .h(move || px(size().1))
        .rounded(px(18.0))
        .overflow_hidden()
        .bg(WELL)
        .border(px(1.0))
        .border_color(LINE)
        .items_center()
        .justify_center()
        .role(AccessibilityRole::Button)
        .label(|| t!("picture.view"))
        .active(|s| s.opacity(0.75))
        .on_press(move || look())
        .child(dynamic(move || match (shown.get(), failed.get()) {
            (Some(data), false) => image(data)
                .object_fit(ResizeMode::Cover)
                .absolute()
                .inset_0()
                .size_full()
                .on_load(move |size: &Size<DevicePixels>| {
                    // Of a screen like this one, most often.
                    let (w, h) = (size.width.0 as f32 / 2.0, size.height.0 as f32 / 2.0);
                    if w > 0.0 && h > 0.0 {
                        shape.set(Some((w, h)));
                    }
                })
                .on_error(move |_: &str| failed.set(true))
                .into_element(),
            (_, true) => icon(IMAGE, 24.0, INK3).into_element(),
            _ => busy().into_element(),
        }));
    // The system's own menu: with a mouse's other button, or held.
    if os() != Os::Ios {
        return tile
            .on_context_menu(move |_: &ContextMenuEvent| {
                let (opens, computer, pic) = (opens.clone(), computer.clone(), pic.clone());
                drop(popup_menu(vec![
                    MenuItem::new(t!("common.copy_image")).symbol("doc.on.doc").on_select(move || copy(&computer, pic.clone())),
                    MenuItem::new(t!("common.open")).symbol("arrow.up.left.and.arrow.down.right").on_select(move || opens()),
                ]));
            })
            .into_element();
    }
    context_menu()
        .items(|| vec![MenuButtonItem::new("copy", t!("common.copy_image")).icon("doc.on.doc"), MenuButtonItem::new("open", t!("common.open")).icon("arrow.up.left.and.arrow.down.right")])
        .on_select(move |what: &SharedString| match &**what {
            "copy" => copy(&computer, pic.clone()),
            _ => opens(),
        })
        .trigger(tile)
        .into_element()
}

/// One over the line to type in.
#[derive(Clone, PartialEq)]
enum Tile {
    There(Sent),
    Going(Going),
}

impl Tile {
    fn id(&self) -> u64 {
        match self {
            Tile::There(sent) => sent.id,
            Tile::Going(going) => going.id,
        }
    }
}

/// Those that go with the next message, over the line to type in, and those
/// that are still on their way to the computer, as they were added.
pub fn waiting(carry: &Carry) -> impl IntoElement {
    let (going, sent) = (carry.going, carry.sent.expect("a conversation has a place for files"));
    let all = computed(move || {
        let mut all: Vec<Tile> = sent.with(|all| all.iter().cloned().map(Tile::There).collect());
        going.with(|late| all.extend(late.iter().cloned().map(Tile::Going)));
        all.sort_by_key(Tile::id);
        all
    });
    let row = element_ref();
    // What was just added is at the end.
    let (end, had) = (row.clone(), std::cell::Cell::new(0));
    effect(move || {
        let now = all.with(Vec::len);
        if now > had.replace(now) {
            let end = end.clone();
            spawn(async move {
                timer(std::time::Duration::from_millis(60)).await;
                end.scroll_to_end(true);
            });
        }
    });
    let carry = carry.clone();
    when(move || !all.with(Vec::is_empty), move || {
        let carry = carry.clone();
        scroll()
            .horizontal()
            .element_ref(&row)
            .w_full()
            .h(px(74.0))
            .child(view().flex_row().gap(px(8.0)).pt(px(10.0)).px(px(12.0)).child(each(
                move || all.get(),
                Tile::id,
                move |one, _| waits(one, carry.clone()),
            )))
    })
}

fn waits(one: ReadSignal<Tile>, carry: Carry) -> impl IntoElement {
    let id = one.with_untracked(Tile::id);
    let (going, sent) = (carry.going, carry.sent);
    let small = |data: SharedString| image(data).object_fit(ResizeMode::Cover).size(px(64.0)).rounded(px(14.0));
    let face = dynamic(move || {
        let tag = |name: &str, more: String| slip(name, more).bg(FIELD).pr(px(32.0));
        match one.get() {
            Tile::There(Sent { data: Some(data), .. }) => small(data).into_element(),
            Tile::There(Sent { name, size, .. }) => tag(&name, format!("{} · {}", kind_of(&name), size_of(size))).into_element(),
            Tile::Going(Going { file, data, failed, .. }) => {
                let looks = match data {
                    Some(data) => {
                        let mark = if failed { icon(RELOAD, 22.0, INK).into_element() } else { view().mr(px(10.0)).child(busy()).into_element() };
                        view()
                            .child(small(data).opacity(0.4))
                            .child(view().absolute().inset_0().items_center().justify_center().child(mark))
                    }
                    None => tag(&file.name, t!(if failed { "picture.failed" } else { "picture.going" })),
                };
                if failed {
                    let carry = carry.clone();
                    looks.role(AccessibilityRole::Button).label(|| t!("picture.again")).on_press(move || carry.again(id)).into_element()
                } else {
                    looks.into_element()
                }
            }
        }
    });
    view().child(face).child(
        view()
            .absolute()
            .top(px(4.0))
            .right(px(4.0))
            .size(px(22.0))
            .rounded(px(11.0))
            .items_center()
            .justify_center()
            .bg(rgba(0x000000A6))
            .hit_slop(EdgeInsets::all(px(11.0)))
            .role(AccessibilityRole::Button)
            .label(move || {
                t!(one.with(|one| match one {
                    Tile::There(Sent { data: Some(_), .. }) => "picture.remove",
                    Tile::There(_) => "picture.remove.file",
                    Tile::Going(_) => "picture.cancel",
                }))
            })
            .on_press(move || {
                going.update(|all| all.retain(|g| g.id != id));
                if let Some(sent) = sent {
                    sent.update(|all| all.retain(|s| s.id != id));
                }
            })
            .child(icon(CLOSE, 11.0, WHITE)),
    )
}
