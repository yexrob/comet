//! What is open at this Mac, and what could be opened.

use std::{
    collections::HashMap,
    path::Path,
    sync::Mutex,
    time::{Duration, Instant},
};

use comet_link::wire::{App, Area, Window};
use objc2::rc::Retained;
use objc2_app_kit::{NSApplicationActivationPolicy, NSRunningApplication, NSWorkspace, NSWorkspaceOpenConfiguration};
use objc2_core_foundation::{
    CFArray, CFBoolean, CFDictionary, CFNumber, CFPreferencesCopyAppValue, CFRetained, CFString, CFType, CGRect, ConcreteType,
};
use objc2_core_graphics::{
    CGRectMakeWithDictionaryRepresentation, CGSessionCopyCurrentDictionary, CGWindowListCopyWindowInfo, CGWindowListOption,
    kCGNullWindowID, kCGWindowAlpha, kCGWindowBounds, kCGWindowIsOnscreen, kCGWindowLayer, kCGWindowName, kCGWindowNumber,
    kCGWindowOwnerPID,
};
use objc2_foundation::{NSBundle, NSFileManager, NSString, NSURL};

use super::ax::Element;

/// What is smaller is no window to look at: macOS itself has some that carry
/// a mark or a button.
const LEAST: (f64, f64) = (120.0, 80.0);
/// So long a look at the folders of applications is good for.
const FRESH: Duration = Duration::from_secs(60);

type Info = CFDictionary<CFString, CFType>;

fn get<T: ConcreteType>(info: &Info, key: &CFString) -> Option<CFRetained<T>> {
    info.get(key)?.downcast().ok()
}

/// A window as the window server has it: also a menu, or a list that hangs
/// down from a field.
#[derive(Debug, Clone, PartialEq)]
pub struct Pane {
    pub id: u32,
    pub pid: i32,
    /// 0 for a window that others can cover.
    pub layer: i64,
    pub alpha: f64,
    pub place: Area,
    pub title: String,
    pub on_screen: bool,
}

impl Pane {
    fn read(info: &Info) -> Option<Self> {
        // SAFETY: names that never change.
        let (number, pid, layer, alpha, bounds, name, on_screen) = unsafe {
            (kCGWindowNumber, kCGWindowOwnerPID, kCGWindowLayer, kCGWindowAlpha, kCGWindowBounds, kCGWindowName, kCGWindowIsOnscreen)
        };
        let whole = |key| get::<CFNumber>(info, key)?.as_i64();
        let mut rect = CGRect::default();
        // SAFETY: a dictionary, and room for what it says.
        unsafe { CGRectMakeWithDictionaryRepresentation(Some(&*get::<CFDictionary>(info, bounds)?), &mut rect) }.then_some(())?;
        Some(Self {
            id: whole(number)? as u32,
            pid: whole(pid)? as i32,
            layer: whole(layer)?,
            alpha: get::<CFNumber>(info, alpha).and_then(|n| n.as_f64()).unwrap_or(1.0),
            place: Area { x: rect.origin.x, y: rect.origin.y, wide: rect.size.width, high: rect.size.height },
            title: get::<CFString>(info, name).map(|name| name.to_string()).unwrap_or_default(),
            on_screen: get::<CFBoolean>(info, on_screen).is_some_and(|on| on.as_bool()),
        })
    }

    /// Whether it is one that a person would call a window.
    pub fn is_window(&self) -> bool {
        self.layer == 0 && self.alpha > 0.0 && self.place.wide >= LEAST.0 && self.place.high >= LEAST.1
    }
}

fn list(which: CGWindowListOption, of: u32) -> Vec<Pane> {
    let Some(all) = CGWindowListCopyWindowInfo(which, of) else { return Vec::new() };
    // SAFETY: that is what the system says it gives.
    let all = unsafe { CFRetained::cast_unchecked::<CFArray<Info>>(all) };
    all.iter().filter_map(|info| Pane::read(&info)).collect()
}

/// What is on the screen, front to back.
pub fn on_screen() -> Vec<Pane> {
    list(CGWindowListOption::OptionOnScreenOnly | CGWindowListOption::ExcludeDesktopElements, kCGNullWindowID)
}

/// What is above a window, front to back, and that one last. Quicker than
/// all; without the window itself if that is not on the screen.
pub fn above(id: u32) -> Vec<Pane> {
    list(CGWindowListOption::OptionOnScreenAboveWindow | CGWindowListOption::OptionIncludingWindow, id)
}

/// One window, also when it is not on the screen.
pub fn pane(id: u32) -> Option<Pane> {
    list(CGWindowListOption::OptionIncludingWindow, id).into_iter().find(|pane| pane.id == id)
}

/// How high the menu bar of a display is, if it has one.
pub fn bar(panes: &[Pane], display: &Area) -> f64 {
    let is_bar = |pane: &&Pane| {
        let place = &pane.place;
        pane.layer == 24 && (place.x, place.y, place.wide) == (display.x, display.y, display.wide) && place.high < 60.0
    };
    panes.iter().find(is_bar).map_or(0.0, |pane| pane.place.high)
}

/// A program that has windows.
#[derive(Debug, Clone, PartialEq)]
struct Program {
    path: String,
    name: String,
    /// It has a place in the Dock, and not only something in the menu bar.
    regular: bool,
}

fn path_of(app: &NSRunningApplication) -> Option<String> {
    let url = app.bundleURL().or_else(|| app.executableURL())?;
    Some(url.path()?.to_string())
}

fn program(pid: i32) -> Option<Program> {
    // A number may be given again, but not to one that takes over windows.
    static KNOWN: Mutex<Option<HashMap<i32, (Program, Instant)>>> = Mutex::new(None);
    let mut known = KNOWN.lock().unwrap();
    let known = known.get_or_insert_default();
    if let Some((program, at)) = known.get(&pid)
        && at.elapsed() < Duration::from_secs(5)
    {
        return Some(program.clone());
    }
    let app = NSRunningApplication::runningApplicationWithProcessIdentifier(pid)?;
    let path = path_of(&app)?;
    let program = Program {
        name: app.localizedName().map_or_else(|| name_of(&path), |name| name.to_string()),
        path: of_the_folder(&app).unwrap_or(path),
        regular: app.activationPolicy() == NSApplicationActivationPolicy::Regular,
    };
    known.retain(|_, (_, at)| at.elapsed() < Duration::from_secs(60));
    known.insert(pid, (program.clone(), Instant::now()));
    Some(program)
}

/// Which application this program is: [`App::id`].
pub fn app(pid: i32) -> Option<String> {
    Some(program(pid)?.path)
}

/// The windows that are open, the front one first.
pub fn open() -> Vec<Window> {
    let own = std::process::id() as i32;
    on_screen()
        .into_iter()
        .filter(|pane| pane.is_window() && pane.pid != own)
        .filter_map(|pane| {
            let of = program(pane.pid)?;
            // What lives in the menu bar has windows that nobody sees.
            (of.regular || !pane.title.is_empty()).then_some(Window {
                id: pane.id,
                app: of.path,
                name: of.name,
                title: pane.title,
                place: pane.place,
            })
        })
        .collect()
}

/// One of them, whether it is on the screen or not.
pub fn window(pane: &Pane) -> Window {
    let of = program(pane.pid);
    let (app, name) = of.map(|of| (of.path, of.name)).unwrap_or_default();
    Window { id: pane.id, app, name, title: pane.title.clone(), place: pane.place }
}

/// An application that lies in a folder.
#[derive(Debug, Clone)]
struct Lies {
    path: String,
    name: String,
    /// What it calls itself among programs: a running one may say that it
    /// lies somewhere else.
    bundle: Option<String>,
}

const FINDER: &str = "/System/Library/CoreServices/Finder.app";

fn name_of(path: &str) -> String {
    let shown = NSFileManager::defaultManager().displayNameAtPath(&NSString::from_str(path)).to_string();
    shown.strip_suffix(".app").map_or(shown.clone(), str::to_owned)
}

fn folders() -> Vec<String> {
    let mut all: Vec<String> =
        ["/Applications", "/Applications/Utilities", "/System/Applications", "/System/Applications/Utilities"].map(Into::into).into();
    all.extend(std::env::var("HOME").map(|home| format!("{home}/Applications")));
    all
}

fn look_into(folder: &Path, deeper: bool, found: &mut Vec<String>) {
    let Ok(inside) = std::fs::read_dir(folder) else { return };
    for entry in inside.flatten() {
        let path = entry.path();
        if path.extension().is_some_and(|kind| kind == "app") {
            found.extend(path.to_str().map(str::to_owned));
        } else if deeper && entry.file_type().is_ok_and(|kind| kind.is_dir()) && !entry.file_name().as_encoded_bytes().starts_with(b".") {
            look_into(&path, false, found);
        }
    }
}

fn lying() -> Vec<Lies> {
    static LAST: Mutex<Option<(Instant, Vec<Lies>)>> = Mutex::new(None);
    let mut last = LAST.lock().unwrap();
    if let Some((at, found)) = &*last
        && at.elapsed() < FRESH
    {
        return found.clone();
    }
    let mut paths = vec![FINDER.to_owned()];
    for folder in folders() {
        // Some put theirs in a folder of their own.
        look_into(Path::new(&folder), folder != "/Applications/Utilities", &mut paths);
    }
    paths[1..].sort();
    paths.dedup();
    let found: Vec<Lies> = paths
        .into_iter()
        .map(|path| {
            let bundle = NSBundle::bundleWithPath(&NSString::from_str(&path)).and_then(|bundle| bundle.bundleIdentifier());
            Lies { name: name_of(&path), bundle: bundle.map(|id| id.to_string()), path }
        })
        .collect();
    *last = Some((Instant::now(), found.clone()));
    found
}

/// Where one that runs lies as its owner sees it: Safari says it is in a
/// place that no folder shows.
fn of_the_folder(app: &NSRunningApplication) -> Option<String> {
    let bundle = app.bundleIdentifier()?.to_string();
    let path = path_of(app)?;
    let lying = lying();
    let same: Vec<&Lies> = lying.iter().filter(|lies| lies.bundle.as_ref() == Some(&bundle)).collect();
    same.iter().find(|lies| lies.path == path).or(same.first()).map(|lies| lies.path.clone())
}

/// Whether each display has its own spaces. If not, a window that fills one
/// has all others go black.
pub fn apart() -> bool {
    let spans = CFPreferencesCopyAppValue(&CFString::from_static_str("spans-displays"), &CFString::from_static_str("com.apple.spaces"));
    let spans = spans.and_then(|spans| {
        let flag = spans.downcast_ref::<CFBoolean>().map(CFBoolean::as_bool);
        flag.or_else(|| spans.downcast_ref::<CFNumber>().and_then(CFNumber::as_i64).map(|n| n != 0))
    });
    spans != Some(true)
}

/// What its owner keeps in the Dock, in that order.
fn dock() -> Vec<String> {
    let value = CFPreferencesCopyAppValue(&CFString::from_static_str("persistent-apps"), &CFString::from_static_str("com.apple.dock"));
    let Some(tiles) = value.and_then(|value| value.downcast::<CFArray>().ok()) else { return Vec::new() };
    // SAFETY: preferences hold objects, and their dictionaries have strings
    // as keys.
    let tiles = unsafe { CFRetained::cast_unchecked::<CFArray<CFType>>(tiles) };
    let inside = |info: CFRetained<CFType>, key: &'static str| {
        let info = unsafe { CFRetained::cast_unchecked::<Info>(info.downcast::<CFDictionary>().ok()?) };
        info.get(&CFString::from_static_str(key))
    };
    tiles
        .iter()
        .filter_map(|tile| {
            let url = inside(inside(inside(tile, "tile-data")?, "file-data")?, "_CFURLString")?;
            let url = NSURL::URLWithString(&NSString::from_str(&url.downcast_ref::<CFString>()?.to_string()))?;
            Some(url.path()?.to_string().trim_end_matches('/').to_owned())
        })
        .collect()
}

/// Everything that can be opened: what is in the Dock first and in its order,
/// then what runs, then the others by name.
pub fn apps() -> Vec<App> {
    let running: Vec<String> = NSWorkspace::sharedWorkspace()
        .runningApplications()
        .iter()
        .filter(|app| app.activationPolicy() == NSApplicationActivationPolicy::Regular)
        .filter_map(|app| of_the_folder(&app).or_else(|| path_of(&app)))
        .collect();
    let mut lying = lying();
    for path in &running {
        if !lying.iter().any(|lies| lies.path == *path) && path.ends_with(".app") {
            lying.push(Lies { path: path.clone(), name: name_of(path), bundle: None });
        }
    }
    let mut dock = vec![FINDER.to_owned()];
    dock.extend(self::dock());
    let own = NSBundle::mainBundle().bundlePath().to_string();
    let mut apps: Vec<(usize, App)> = lying
        .into_iter()
        .filter(|lies| lies.path != own)
        .map(|lies| {
            let place = dock.iter().position(|path| *path == lies.path);
            let open = running.contains(&lies.path);
            let app = App { id: lies.path, name: lies.name, open, dock: place.is_some() };
            (place.unwrap_or(if open { usize::MAX - 1 } else { usize::MAX }), app)
        })
        .collect();
    apps.sort_by(|(a, one), (b, other)| a.cmp(b).then_with(|| one.name.to_lowercase().cmp(&other.name.to_lowercase())));
    apps.into_iter().map(|(_, app)| app).collect()
}

/// Opens an application, or brings it to the front. Only one that is known.
pub fn launch(app: &str) {
    if !apps().iter().any(|known| known.id == app) {
        return log::warn!("windows: that is no application of this Mac");
    }
    let config = NSWorkspaceOpenConfiguration::configuration();
    config.setActivates(true);
    let url = NSURL::fileURLWithPath(&NSString::from_str(app));
    NSWorkspace::sharedWorkspace().openApplicationAtURL_configuration_completionHandler(&url, &config, None);
}

/// Whose program is in front: what is typed goes there.
pub fn front() -> Option<i32> {
    Some(NSWorkspace::sharedWorkspace().frontmostApplication()?.processIdentifier())
}

pub fn running(pid: i32) -> Option<Retained<NSRunningApplication>> {
    NSRunningApplication::runningApplicationWithProcessIdentifier(pid)
}

/// What accessibility calls this window. It gives no answer for a program
/// that hangs.
pub fn element(pane: &Pane) -> Option<Element> {
    let all = Element::program(pane.pid)?.elements("AXWindows");
    let numbered = all.iter().find(|window| window.number() == Some(pane.id));
    // Not one that is known to be another: several may fill one display.
    let there = |window: &&Element| window.number().is_none() && window.place().is_some_and(|place| near(&place, &pane.place));
    numbered.or_else(|| all.iter().find(there)).cloned()
}

/// The same place, but for what is rounded.
pub fn near(a: &Area, b: &Area) -> bool {
    [(a.x, b.x), (a.y, b.y), (a.wide, b.wide), (a.high, b.high)].iter().all(|(a, b)| (a - b).abs() < 1.5)
}

/// Closes a window as its red button does: it may ask first.
pub fn close(id: u32) {
    let button = pane(id).and_then(|pane| element(&pane)?.element("AXCloseButton"));
    if !button.is_some_and(|button| button.does("AXPress")) {
        log::warn!("windows: this one cannot be closed");
    }
}

/// Whether somebody has to unlock this Mac before anything can be done.
pub fn locked() -> bool {
    let Some(session) = CGSessionCopyCurrentDictionary() else { return false };
    // SAFETY: its keys are strings.
    let session = unsafe { CFRetained::cast_unchecked::<Info>(session) };
    let is = |value: CFRetained<CFType>| {
        let flag = value.downcast_ref::<CFBoolean>().map(CFBoolean::as_bool);
        flag.or_else(|| value.downcast_ref::<CFNumber>().and_then(CFNumber::as_i64).map(|n| n != 0)).unwrap_or(false)
    };
    session.get(&CFString::from_static_str("CGSSessionScreenIsLocked")).is_some_and(is)
}
