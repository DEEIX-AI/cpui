//! macOS: an `NSStatusItem` in the menu bar, with an `NSMenu` of the system's own.
//!
//! The menu bar opens the menu on any click, and sends no click of its own while there is one, as
//! the Human Interface Guidelines have it. With no menu, the button of the item sends the click.
//! Clicks and picks reach an object of ours that runs on the main thread, from the event loop the
//! application runs, and queue an event there.
//!
//! Scope: this module. Every `unsafe` block has a `// SAFETY:` comment.
#![allow(unsafe_code)] // Objective-C messaging

use std::sync::Arc;

use cidre::objc::Obj;
use cidre::{arc, cg, define_obj_type, ns, objc};
use cpui::Bitmap;

use crate::mailbox::Mailbox;
use crate::tray::menu::Entry;
use crate::{Error, TrayEvent, TrayMenu};

/// `NSVariableStatusItemLength`: as wide as the icon.
const VARIABLE_LENGTH: cg::Float = -1.0;
/// How high the icon is drawn, in points, which fits the menu bar's 24 with room around it.
const HEIGHT: cg::Float = 18.0;

define_obj_type!(
    /// `NSStatusItem`.
    StatusItem(ns::Id)
);

impl StatusItem {
    #[objc::msg_send(button)]
    fn button(&self) -> Option<arc::R<ns::Button>>;

    #[objc::msg_send(setMenu:)]
    fn set_menu(&mut self, menu: Option<&ns::Menu>);
}

/// What `NSStatusBar` has for its items.
trait StatusItems: Obj {
    #[objc::msg_send(statusItemWithLength:)]
    fn status_item_with_len(&self, len: cg::Float) -> Option<arc::R<StatusItem>>;

    #[objc::msg_send(removeStatusItem:)]
    fn remove_status_item(&self, item: &StatusItem);
}

impl StatusItems for ns::StatusBar {}

/// The object a menu item carries: its id.
trait Represented: Obj {
    #[objc::msg_send(representedObject)]
    fn represented_object(&self) -> Option<arc::R<ns::String>>;

    #[objc::msg_send(setRepresentedObject:)]
    fn set_represented_object(&mut self, object: Option<&ns::String>);
}

impl Represented for ns::MenuItem {}

define_obj_type!(
    /// `NSBitmapImageRep`.
    BitmapImageRep(ns::Id)
);

impl BitmapImageRep {
    fn alloc() -> arc::A<Self> {
        // SAFETY: matches AppKit's symbol, the class, which lives as long as the process.
        unsafe extern "C" {
            #[link_name = "OBJC_CLASS_$_NSBitmapImageRep"]
            static CLASS: objc::Class<BitmapImageRep>;
        }
        // SAFETY: reading an immutable static of the framework.
        unsafe { CLASS.alloc() }
    }

    #[objc::msg_send(bitmapData)]
    fn bitmap_data(&self) -> *mut u8;

    #[objc::msg_send(setSize:)]
    fn set_size(&mut self, size: cg::Size);
}

/// The initializer of an allocated `NSBitmapImageRep`.
trait BitmapImageRepInit: Sized {
    #[objc::msg_send(initWithBitmapDataPlanes:pixelsWide:pixelsHigh:bitsPerSample:samplesPerPixel:hasAlpha:isPlanar:colorSpaceName:bytesPerRow:bitsPerPixel:)]
    #[allow(clippy::too_many_arguments)]
    fn init_with_planes(
        self,
        planes: *mut *mut u8,
        width: ns::Integer,
        height: ns::Integer,
        bits_per_sample: ns::Integer,
        samples_per_pixel: ns::Integer,
        has_alpha: bool,
        is_planar: bool,
        color_space: &ns::String,
        bytes_per_row: ns::Integer,
        bits_per_pixel: ns::Integer,
    ) -> Option<arc::R<BitmapImageRep>>;
}

impl BitmapImageRepInit for arc::A<BitmapImageRep> {}

/// The initializer of an allocated `NSImage` with no representation yet.
trait ImageInit: Sized {
    #[objc::msg_send(initWithSize:)]
    fn init_with_size(self, size: cg::Size) -> arc::R<ns::Image>;
}

impl ImageInit for arc::A<ns::Image> {}

/// What an `NSImage` is given to draw, and how the menu bar draws it.
trait Representations: Obj {
    #[objc::msg_send(addRepresentation:)]
    fn add_representation(&mut self, rep: &BitmapImageRep);

    #[objc::msg_send(setTemplate:)]
    fn set_template(&mut self, template: bool);
}

impl Representations for ns::Image {}

/// The target's state.
struct Inbox {
    inbox: Arc<Mailbox<TrayEvent>>,
}

define_obj_type!(
    /// The target of the item's button and of the menu's items.
    Target,
    Inbox,
    CpuiTrayTarget
);

#[objc::add_methods]
impl Target {
    /// The button of the item, when it has no menu. The sender is the control.
    #[objc::overrides(clicked:)]
    fn clicked(&self, _sender: &ns::Id) {
        self.inner().inbox.push(TrayEvent::Clicked);
    }

    /// An item of the menu, which carries its id as its represented object. The sender is the
    /// item.
    #[objc::overrides(picked:)]
    fn picked(&self, sender: &ns::MenuItem) {
        // Read by its length, so that an id comes back as it was given.
        let id = sender.represented_object().map(|id| id.as_cf().to_string());
        self.inner().inbox.push(TrayEvent::Menu(id.unwrap_or_default()));
    }
}

/// The selectors of the target's methods.
fn clicked() -> &'static objc::Sel {
    // SAFETY: a NUL-terminated selector name.
    unsafe { objc::sel_reg_name(c"clicked:".as_ptr()) }
}

fn picked() -> &'static objc::Sel {
    // SAFETY: a NUL-terminated selector name.
    unsafe { objc::sel_reg_name(c"picked:".as_ptr()) }
}

pub(crate) struct Backend {
    item: arc::R<StatusItem>,
    button: arc::R<ns::Button>,
    /// The item and the menu hold their target weakly, so it is kept here.
    target: arc::R<Target>,
}

impl std::fmt::Debug for Backend {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Backend").finish_non_exhaustive()
    }
}

impl Backend {
    pub(crate) fn new(
        inbox: &Arc<Mailbox<TrayEvent>>,
        _app_id: &str,
        icon: &Bitmap,
    ) -> Result<Backend, Error> {
        if !ns::Thread::is_main_thread() {
            return Err(Error::Unavailable(
                "the tray icon on macOS is made on the main thread".into(),
            ));
        }
        // The application exists by now, and the status item is retained here, as the system does
        // not retain it.
        let _ = ns::App::shared();
        let item = ns::StatusBar::system()
            .status_item_with_len(VARIABLE_LENGTH)
            .ok_or_else(|| Error::Unavailable("the menu bar gave no item".into()))?;
        let mut button = item
            .button()
            .ok_or_else(|| Error::Unavailable("the menu bar item has no button".into()))?;
        let target = Target::with(Inbox {
            inbox: inbox.clone(),
        });
        // The target outlives the button's use of it, as the backend holds it, and `clicked:` is
        // a method of its class.
        button.set_target(Some(&target));
        button.set_action(clicked());
        let backend = Backend {
            item,
            button,
            target,
        };
        backend.set_icon(icon);
        Ok(backend)
    }

    pub(crate) fn set_icon(&self, icon: &Bitmap) {
        self.button.retained().set_image(image(icon).as_deref());
    }

    pub(crate) fn set_tooltip(&self, tooltip: &str) {
        let tooltip = ns::String::with_str(tooltip);
        self.button.retained().set_tool_tip(Some(&tooltip));
    }

    pub(crate) fn set_menu(&self, menu: &TrayMenu) {
        let menu = (!menu.entries().is_empty()).then(|| self.menu(menu));
        // The item retains the menu.
        self.item.retained().set_menu(menu.as_deref());
    }

    fn menu(&self, menu: &TrayMenu) -> arc::R<ns::Menu> {
        let mut ns_menu = ns::Menu::new();
        // Disabled items stay as given, not as the system's validation sees them.
        ns_menu.set_autoenables_items(false);
        for entry in menu.entries() {
            let item = match entry {
                Entry::Separator => ns::MenuItem::separator_item(),
                Entry::Item(item) => {
                    let mut ns_item = self.menu_item(&item.label, Some(picked()));
                    ns_item.set_represented_object(Some(&ns::String::with_str(&item.id)));
                    ns_item.set_enabled(!item.disabled);
                    ns_item.set_state(if item.checked == Some(true) {
                        ns::ControlStateValue::ON
                    } else {
                        ns::ControlStateValue::OFF
                    });
                    ns_item
                }
                Entry::Submenu { label, menu } => {
                    let mut ns_item = self.menu_item(label, None);
                    ns_item.set_submenu(Some(&self.menu(menu)));
                    ns_item
                }
            };
            ns_menu.add_item(&item);
        }
        ns_menu
    }

    /// An item that sends `action`, which the target has, to the target.
    fn menu_item(&self, title: &str, action: Option<&objc::Sel>) -> arc::R<ns::MenuItem> {
        let mut item = ns::MenuItem::with_title_action_key_equivalent(
            &ns::String::with_str(title),
            action,
            &ns::String::new(),
        );
        item.set_target(Some(&self.target));
        item
    }
}

impl Drop for Backend {
    fn drop(&mut self) {
        // The item is the one the bar gave. The button and the menu no longer send to the target,
        // which is about to go.
        self.button.set_target(None);
        self.item.set_menu(None);
        ns::StatusBar::system().remove_status_item(&self.item);
    }
}

/// The icon as an `NSImage` `HEIGHT` points high, in the pixels it has, or nothing for an icon
/// with no pixels.
fn image(icon: &Bitmap) -> Option<arc::R<ns::Image>> {
    let (width, height) = icon.size();
    if width == 0 || height == 0 {
        return None;
    }
    let mut rep = BitmapImageRep::alloc().init_with_planes(
        std::ptr::null_mut(),
        width as ns::Integer,
        height as ns::Integer,
        8,
        4,
        true,
        false,
        &ns::String::with_str("NSDeviceRGBColorSpace"),
        (width * 4) as ns::Integer,
        32,
    )?;
    let data = rep.bitmap_data();
    if data.is_null() {
        return None;
    }
    // SAFETY: the representation owns the buffer it made for `width * 4 * height` bytes, and
    // nothing else reads or writes it while the slice lives.
    let pixels =
        unsafe { std::slice::from_raw_parts_mut(data, width as usize * height as usize * 4) };
    // Premultiplied by alpha, as an image of no bitmap format is.
    for (to, from) in pixels.as_chunks_mut::<4>().0.iter_mut().zip(icon.rgba().as_chunks::<4>().0) {
        let alpha = u16::from(from[3]);
        for channel in 0..3 {
            to[channel] = ((u16::from(from[channel]) * alpha + 127) / 255) as u8;
        }
        to[3] = from[3];
    }
    let size = cg::Size {
        width: HEIGHT * cg::Float::from(width) / cg::Float::from(height),
        height: HEIGHT,
    };
    rep.set_size(size);
    let mut image = ns::Image::alloc().init_with_size(size);
    image.add_representation(&rep);
    image.set_template(is_template(icon));
    Some(image)
}

/// Whether the icon is black and transparent pixels alone, which the menu bar draws in the color
/// it needs, white on a dark bar, as a template image.
fn is_template(icon: &Bitmap) -> bool {
    let mut any = false;
    for pixel in icon.rgba().as_chunks::<4>().0 {
        if pixel[3] != 0 {
            any = true;
            if pixel[..3] != [0, 0, 0] {
                return false;
            }
        }
    }
    any
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_black_and_transparent_pixels_make_a_template() {
        let black = [[0, 0, 0, 255], [255, 255, 255, 0]].concat();
        assert!(is_template(&Bitmap::from_rgba(2, 1, black).unwrap()));
        let colored = [[0, 0, 0, 255], [0, 0, 255, 255]].concat();
        assert!(!is_template(&Bitmap::from_rgba(2, 1, colored).unwrap()));
        assert!(!is_template(
            &Bitmap::from_rgba(1, 1, vec![0, 0, 0, 0]).unwrap()
        ));
    }
}
