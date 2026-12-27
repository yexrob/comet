//! Asks other programs about what they show, and moves it: what macOS calls
//! accessibility. Whoever may press keys may do this too.

use std::{
    ffi::c_void,
    ptr::NonNull,
    sync::{Once, OnceLock},
};

use comet_link::wire::Area;
use objc2_core_foundation::{CFArray, CFBoolean, CFNumber, CFRange, CFRetained, CFString, CFType, CGPoint, CGRect, CGSize, ConcreteType};

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C-unwind" {
    fn AXUIElementCreateSystemWide() -> Option<NonNull<CFType>>;
    fn AXUIElementCreateApplication(pid: i32) -> Option<NonNull<CFType>>;
    fn AXUIElementCopyAttributeValue(element: &CFType, name: &CFString, value: &mut Option<NonNull<CFType>>) -> i32;
    fn AXUIElementCopyMultipleAttributeValues(element: &CFType, names: &CFArray, options: u32, values: &mut Option<NonNull<CFType>>) -> i32;
    fn AXUIElementCopyParameterizedAttributeValue(element: &CFType, name: &CFString, of: &CFType, value: &mut Option<NonNull<CFType>>) -> i32;
    fn AXUIElementIsAttributeSettable(element: &CFType, name: &CFString, settable: &mut u8) -> i32;
    fn AXUIElementSetAttributeValue(element: &CFType, name: &CFString, value: &CFType) -> i32;
    fn AXUIElementPerformAction(element: &CFType, name: &CFString) -> i32;
    fn AXUIElementSetMessagingTimeout(element: &CFType, seconds: f32) -> i32;
    fn AXValueCreate(kind: u32, value: *const c_void) -> Option<NonNull<CFType>>;
    fn AXValueGetValue(value: &CFType, kind: u32, to: *mut c_void) -> u8;
    fn AXValueGetTypeID() -> usize;
}

/// A program that hangs is not waited for longer, in seconds.
const WAIT: f32 = 0.25;

/// A kind of value that needs its own box, and its number.
trait Boxed: Copy + Default {
    const KIND: u32;
}

impl Boxed for CGPoint {
    const KIND: u32 = 1;
}

impl Boxed for CGSize {
    const KIND: u32 = 2;
}

impl Boxed for CGRect {
    const KIND: u32 = 3;
}

/// From where, and how many.
#[repr(transparent)]
#[derive(Clone, Copy)]
struct Range(CFRange);

impl Default for Range {
    fn default() -> Self {
        Self(CFRange { location: 0, length: 0 })
    }
}

impl Boxed for Range {
    const KIND: u32 = 4;
}

fn boxed<T: Boxed>(value: T) -> Option<CFRetained<CFType>> {
    // SAFETY: a value of the kind that is said, of which a copy is made.
    unsafe { AXValueCreate(T::KIND, (&raw const value).cast()).map(|made| CFRetained::from_raw(made)) }
}

fn unboxed<T: Boxed>(from: &CFType) -> Option<T> {
    let mut value = T::default();
    // SAFETY: only of a value that is such a box, and with room for what is
    // said to be in it: it says no if that is something else.
    let got = unsafe {
        objc2_core_foundation::CFGetTypeID(Some(from)) == AXValueGetTypeID()
            && AXValueGetValue(from, T::KIND, (&raw mut value).cast()) != 0
    };
    got.then_some(value)
}

/// Something in another program: itself, a window, a button.
#[derive(Clone, PartialEq)]
pub struct Element(pub(super) CFRetained<CFType>);

// SAFETY: it is a name for something in another program, and never changes.
unsafe impl Send for Element {}
unsafe impl Sync for Element {}

const GLIDES: &str = "AXEnhancedUserInterface";

/// See [`Element::at_once`].
pub struct AtOnce(Option<Element>);

impl Drop for AtOnce {
    fn drop(&mut self) {
        if let Some(program) = &self.0 {
            program.put(GLIDES, true);
        }
    }
}

impl Element {
    /// All there is.
    pub fn all() -> Option<Self> {
        // SAFETY: a new object, this program's to release.
        let all = unsafe { AXUIElementCreateSystemWide().map(|all| CFRetained::from_raw(all)) }?;
        static PATIENCE: Once = Once::new();
        // SAFETY: an element. For this one it holds for all others too.
        PATIENCE.call_once(|| unsafe { _ = AXUIElementSetMessagingTimeout(&all, WAIT) });
        Some(Self(all))
    }

    pub fn program(pid: i32) -> Option<Self> {
        // It says how long to wait.
        Self::all()?;
        // SAFETY: a new object, this program's to release.
        unsafe { AXUIElementCreateApplication(pid).map(|made| Self(CFRetained::from_raw(made))) }
    }

    /// Has the windows of this program go where they are told at once, until
    /// that is dropped. While something reads the screen to people, or acts
    /// as if it did, macOS has them glide there; and what is asked for next
    /// ends that halfway, so that they never get their size.
    pub fn at_once(pid: i32) -> AtOnce {
        let glides = |program: &Self| program.flag(GLIDES) == Some(true) && program.put(GLIDES, false);
        AtOnce(Self::program(pid).filter(glides))
    }

    fn value(&self, name: &'static str) -> Option<CFRetained<CFType>> {
        let mut value = None;
        // SAFETY: an element, the name of what is asked for, and room for the
        // answer, which is this program's to release.
        unsafe {
            let trouble = AXUIElementCopyAttributeValue(&self.0, &CFString::from_static_str(name), &mut value);
            value.filter(|_| trouble == 0).map(|value| CFRetained::from_raw(value))
        }
    }

    fn get<T: ConcreteType>(&self, name: &'static str) -> Option<CFRetained<T>> {
        self.value(name)?.downcast().ok()
    }

    pub fn element(&self, name: &'static str) -> Option<Self> {
        self.value(name).map(Self)
    }

    pub fn elements(&self, name: &'static str) -> Vec<Self> {
        self.get::<CFArray>(name).map(|all| of(all).into_iter().map(Self).collect()).unwrap_or_default()
    }

    pub fn text(&self, name: &'static str) -> Option<String> {
        self.get::<CFString>(name).map(|text| text.to_string())
    }

    /// Whether what it was is no more. A program that is busy says nothing,
    /// and that is something else.
    pub fn is_gone(&self) -> bool {
        const INVALID: i32 = -25202;
        let mut value = None;
        // SAFETY: as for a value; what comes back is released.
        unsafe {
            let trouble = AXUIElementCopyAttributeValue(&self.0, &CFString::from_static_str("AXRole"), &mut value);
            drop(value.map(|value| CFRetained::<CFType>::from_raw(value)));
            trouble == INVALID
        }
    }

    pub fn flag(&self, name: &'static str) -> Option<bool> {
        self.get::<CFBoolean>(name).map(|flag| flag.as_bool())
    }

    /// Several at once, which takes no longer than one. What it does not have
    /// is nothing.
    pub fn several<const N: usize>(&self, names: [&'static str; N]) -> [Value; N] {
        let names: Vec<_> = names.into_iter().map(CFString::from_static_str).collect();
        let names = CFArray::from_retained_objects(&names);
        let mut values = None;
        // SAFETY: as for one; an array of strings, and an array comes back.
        let values = unsafe {
            let trouble = AXUIElementCopyMultipleAttributeValues(&self.0, names.as_ref(), 0, &mut values);
            values.filter(|_| trouble == 0).map(|values| CFRetained::from_raw(values))
        };
        let mut values = values.and_then(|values| values.downcast::<CFArray>().ok()).map(of).unwrap_or_default().into_iter();
        std::array::from_fn(|_| Value(values.next()))
    }

    /// Where it is on the desktop.
    pub fn place(&self) -> Option<Area> {
        let at: CGPoint = unboxed(&*self.value("AXPosition")?)?;
        let size: CGSize = unboxed(&*self.value("AXSize")?)?;
        Some(Area { x: at.x, y: at.y, wide: size.width, high: size.height })
    }

    pub fn move_to(&self, x: f64, y: f64) -> bool {
        boxed(CGPoint { x, y }).is_some_and(|to| self.set("AXPosition", &to))
    }

    pub fn resize(&self, wide: f64, high: f64) -> bool {
        boxed(CGSize { width: wide, height: high }).is_some_and(|to| self.set("AXSize", &to))
    }

    /// Where the next letter goes, on the desktop.
    pub fn caret(&self) -> Option<Area> {
        let Range(at) = unboxed(&*self.value("AXSelectedTextRange")?)?;
        // At the end there is nothing whose place could be told: then it is
        // right of the last letter.
        let empty = Range(CFRange { location: at.location, length: 0 });
        let last = Range(CFRange { location: (at.location - 1).max(0), length: 1 });
        let bounds = |of: Range| {
            let (of, mut value) = (boxed(of)?, None);
            // SAFETY: as for the others, with a range as what it is asked of.
            let value = unsafe {
                let name = CFString::from_static_str("AXBoundsForRange");
                let trouble = AXUIElementCopyParameterizedAttributeValue(&self.0, &name, &of, &mut value);
                value.filter(|_| trouble == 0).map(|value| CFRetained::from_raw(value))
            }?;
            unboxed::<CGRect>(&value).filter(|rect| rect.size.height > 1.0)
        };
        let (x, rect) = match bounds(empty) {
            Some(rect) => (rect.origin.x, rect),
            None => bounds(last).map(|rect| (rect.origin.x + rect.size.width, rect))?,
        };
        Some(Area { x, y: rect.origin.y, wide: 0.0, high: rect.size.height })
    }

    pub fn may_set(&self, name: &'static str) -> bool {
        let mut may = 0;
        // SAFETY: an element, a name, and room for the answer.
        unsafe { AXUIElementIsAttributeSettable(&self.0, &CFString::from_static_str(name), &mut may) == 0 && may != 0 }
    }

    pub fn put(&self, name: &'static str, flag: bool) -> bool {
        self.set(name, CFBoolean::new(flag))
    }

    fn set(&self, name: &'static str, value: &CFType) -> bool {
        // SAFETY: an element, a name, and a value that the other end checks.
        unsafe { AXUIElementSetAttributeValue(&self.0, &CFString::from_static_str(name), value) == 0 }
    }

    pub fn does(&self, what: &'static str) -> bool {
        // SAFETY: an element, and the name of what it is to do.
        unsafe { AXUIElementPerformAction(&self.0, &CFString::from_static_str(what)) == 0 }
    }

    /// The number the window server has for a window. macOS has no public way
    /// to it: where this one is gone, [`Element::place`] has to do.
    pub fn number(&self) -> Option<u32> {
        type Number = unsafe extern "C-unwind" fn(&CFType, &mut u32) -> i32;
        static NUMBER: OnceLock<Option<Number>> = OnceLock::new();
        let number = (*NUMBER.get_or_init(|| {
            // SAFETY: looks for a name. What has it takes these two.
            unsafe {
                let found = libc::dlsym(libc::RTLD_DEFAULT, c"_AXUIElementGetWindow".as_ptr());
                (!found.is_null()).then(|| std::mem::transmute::<*mut c_void, Number>(found))
            }
        }))?;
        let mut id = 0;
        // SAFETY: an element, and room for the number.
        (unsafe { number(&self.0, &mut id) } == 0 && id != 0).then_some(id)
    }
}

/// One of several answers.
pub struct Value(Option<CFRetained<CFType>>);

impl Value {
    pub fn text(&self) -> Option<String> {
        self.0.as_ref()?.downcast_ref::<CFString>().map(CFString::to_string)
    }

    pub fn flag(&self) -> Option<bool> {
        self.0.as_ref()?.downcast_ref::<CFBoolean>().map(CFBoolean::as_bool)
    }

    pub fn number(&self) -> Option<i64> {
        self.0.as_ref()?.downcast_ref::<CFNumber>().and_then(CFNumber::as_i64)
    }

    pub fn elements(self) -> Vec<Element> {
        let all = self.0.and_then(|all| all.downcast::<CFArray>().ok());
        all.map(|all| of(all).into_iter().map(Element).collect()).unwrap_or_default()
    }
}

/// What is in an array that came from another program.
fn of(array: CFRetained<CFArray>) -> Vec<CFRetained<CFType>> {
    // SAFETY: these arrays hold objects, of whatever kind.
    unsafe { CFRetained::cast_unchecked::<CFArray<CFType>>(array) }.to_vec()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_box_gives_back_what_it_got_and_nothing_else() {
        let at = CGPoint { x: 12.5, y: -3.0 };
        let made = boxed(at).unwrap();
        assert_eq!(unboxed::<CGPoint>(&made), Some(at));
        assert_eq!(unboxed::<CGSize>(&made), None);
        assert_eq!(unboxed::<CGPoint>(&CFString::from_static_str("12.5")), None);
        let range = boxed(Range(CFRange { location: 3, length: 4 })).unwrap();
        assert_eq!(unboxed::<Range>(&range).map(|Range(r)| (r.location, r.length)), Some((3, 4)));
    }
}
