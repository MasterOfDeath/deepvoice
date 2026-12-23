//! Drag-reorderable microphone priority list. This is intentionally a small
//! custom NSView instead of a table: reordering is local, immediate, and
//! needs no model, delegate, or drag-pasteboard machinery.

use crate::settings::MicPreference;
use objc2::rc::Retained;
use objc2::{DefinedClass, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{
    NSBezierPath, NSColor, NSEvent, NSFont, NSFontWeightMedium, NSFontWeightSemibold,
    NSStringDrawing, NSStringDrawingOptions, NSView,
};
use objc2_foundation::{
    NSDictionary, NSObjectProtocol, NSPoint, NSRect, NSSize, NSString,
};
use std::cell::{Cell, RefCell};

pub const ROW_HEIGHT: f64 = 41.0;
const ROW_INSET: f64 = 2.0;
const ROW_BODY: f64 = 37.0;

#[derive(Clone, Debug)]
pub struct MicRow {
    pub preference: MicPreference,
    pub title: String,
    pub subtitle: String,
    pub present: bool,
    pub is_default: bool,
}

#[derive(Debug)]
pub struct MicListIvars {
    rows: RefCell<Vec<MicRow>>,
    selected: Cell<Option<usize>>,
    drag_from: Cell<Option<usize>>,
    drag_slot: Cell<Option<usize>>,
}

define_class!(
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "DeepVoiceMicListView"]
    #[ivars = MicListIvars]
    pub struct MicListView;

    unsafe impl NSObjectProtocol for MicListView {}

    impl MicListView {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        #[unsafe(method(acceptsFirstMouse:))]
        fn accepts_first_mouse(&self, _event: &NSEvent) -> bool {
            true
        }

        #[unsafe(method(mouseDown:))]
        fn mouse_down(&self, event: &NSEvent) {
            let p = self.convertPoint_fromView(event.locationInWindow(), None);
            if let Some(index) = self.index_at(p) {
                self.ivars().selected.set(Some(index));
                self.ivars().drag_from.set(Some(index));
                self.ivars().drag_slot.set(None);
                self.setNeedsDisplay(true);
            }
        }

        #[unsafe(method(mouseDragged:))]
        fn mouse_dragged(&self, event: &NSEvent) {
            let Some(from) = self.ivars().drag_from.get() else {
                return;
            };
            let rows = self.ivars().rows.borrow().len();
            let p = self.convertPoint_fromView(event.locationInWindow(), None);
            let slot = ((p.y / ROW_HEIGHT).round() as isize).clamp(0, rows as isize) as usize;
            self.ivars().drag_slot.set(Some(slot));
            let _ = from;
            self.setNeedsDisplay(true);
        }

        #[unsafe(method(mouseUp:))]
        fn mouse_up(&self, _event: &NSEvent) {
            let from = self.ivars().drag_from.take();
            let slot = self.ivars().drag_slot.take();
            if let (Some(from), Some(slot)) = (from, slot) {
                let mut rows = self.ivars().rows.borrow().clone();
                if from < rows.len() {
                    let mut to = slot.min(rows.len());
                    if to > from {
                        to -= 1;
                    }
                    if to != from {
                        let row = rows.remove(from);
                        rows.insert(to, row);
                        let prefs = rows.iter().map(|row| row.preference.clone()).collect();
                        self.ivars().rows.replace(rows);
                        self.ivars().selected.set(Some(to));
                        crate::app::on_mic_list_reordered(prefs);
                    }
                }
            }
            self.setNeedsDisplay(true);
        }

        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _dirty_rect: NSRect) {
            let rows = self.ivars().rows.borrow().clone();
            let selected = self.ivars().selected.get();
            let dragging = self.ivars().drag_from.get();
            let slot = self.ivars().drag_slot.get();
            for (index, row) in rows.iter().enumerate() {
                let rect = NSRect::new(
                    NSPoint::new(0.0, index as f64 * ROW_HEIGHT + ROW_INSET),
                    NSSize::new(self.bounds().size.width, ROW_BODY),
                );
                let is_selected = selected == Some(index);
                let path = NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(rect, 9.0, 9.0);
                let fill = if is_selected {
                    NSColor::controlAccentColor().colorWithAlphaComponent(0.20)
                } else if dragging == Some(index) {
                    NSColor::controlAccentColor().colorWithAlphaComponent(0.10)
                } else {
                    NSColor::controlBackgroundColor().colorWithAlphaComponent(0.72)
                };
                fill.setFill();
                path.fill();

                let fg = if row.present {
                    NSColor::labelColor()
                } else {
                    NSColor::tertiaryLabelColor()
                };
                let muted = NSColor::secondaryLabelColor();
                // Grip dots
                let grip = NSColor::quaternaryLabelColor();
                grip.setFill();
                for gy in [10.0, 15.0, 20.0, 25.0] {
                    let dot = NSBezierPath::bezierPathWithOvalInRect(NSRect::new(
                        NSPoint::new(12.0, rect.origin.y + gy + 1.0),
                        NSSize::new(3.0, 3.0),
                    ));
                    dot.fill();
                }

                // Priority number
                let num = NSString::from_str(&format!("{}", index + 1));
                let num_attrs = text_attrs(12.0, &muted, true);
                unsafe {
                    num.drawAtPoint_withAttributes(
                        NSPoint::new(28.0, rect.origin.y + 11.0),
                        Some(&num_attrs),
                    );
                }

                let title = NSString::from_str(&row.title);
                let title_attrs = text_attrs(13.0, &fg, false);
                unsafe {
                    title.drawAtPoint_withAttributes(
                        NSPoint::new(47.0, rect.origin.y + 4.0),
                        Some(&title_attrs),
                    );
                }
                let subtitle = NSString::from_str(&row.subtitle);
                let subtitle_attrs = text_attrs(10.5, &muted, false);
                unsafe {
                    subtitle.drawAtPoint_withAttributes(
                        NSPoint::new(47.0, rect.origin.y + 21.5),
                        Some(&subtitle_attrs),
                    );
                }
            }
            if let Some(slot) = slot {
                let y = (slot as f64 * ROW_HEIGHT + ROW_INSET).clamp(1.0, self.bounds().size.height - 2.0);
                let line = NSBezierPath::bezierPathWithRect(NSRect::new(
                    NSPoint::new(8.0, y - 1.0),
                    NSSize::new((self.bounds().size.width - 16.0).max(0.0), 2.0),
                ));
                NSColor::controlAccentColor().setFill();
                line.fill();
            }
        }
    }
);

impl MicListView {
    pub fn new(mtm: objc2::MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(MicListIvars {
            rows: RefCell::new(Vec::new()),
            selected: Cell::new(None),
            drag_from: Cell::new(None),
            drag_slot: Cell::new(None),
        });
        unsafe {
            msg_send![
                super(this),
                initWithFrame: NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(600.0, 0.0))
            ]
        }
    }

    pub fn set_rows(&self, rows: Vec<MicRow>) {
        let len = rows.len();
        self.ivars().rows.replace(rows);
        let selected = self.ivars().selected.get();
        if selected.is_some_and(|index| index >= len) {
            self.ivars().selected.set(None);
        }
        let height = len as f64 * ROW_HEIGHT;
        let mut frame = self.frame();
        frame.size.height = height;
        self.setFrame(frame);
        self.setNeedsDisplay(true);
    }

    pub fn rows(&self) -> Vec<MicRow> {
        self.ivars().rows.borrow().clone()
    }

    pub fn selected_index(&self) -> Option<usize> {
        self.ivars().selected.get()
    }

    /// Keyboard/button alternative to dragging: move the selected row by
    /// `delta` and persist the new priority.
    pub fn move_selected(&self, delta: isize) -> Option<Vec<MicPreference>> {
        let Some(selected) = self.ivars().selected.get() else {
            return None;
        };
        let mut rows = self.ivars().rows.borrow().clone();
        let Some(target) = selected.checked_add_signed(delta) else {
            return None;
        };
        if target >= rows.len() {
            return None;
        }
        rows.swap(selected, target);
        let prefs = rows.iter().map(|row| row.preference.clone()).collect();
        self.ivars().rows.replace(rows);
        self.ivars().selected.set(Some(target));
        self.setNeedsDisplay(true);
        Some(prefs)
    }

    fn index_at(&self, p: NSPoint) -> Option<usize> {
        if p.x < 0.0 || p.y < 0.0 || p.x > self.bounds().size.width {
            return None;
        }
        let index = (p.y / ROW_HEIGHT).floor() as usize;
        (index < self.ivars().rows.borrow().len()).then_some(index)
    }
}

fn text_attrs(
    size: f64,
    color: &Retained<NSColor>,
    semibold: bool,
) -> Retained<NSDictionary<objc2_foundation::NSString, objc2::runtime::AnyObject>> {
    let weight = unsafe { if semibold { NSFontWeightSemibold } else { NSFontWeightMedium } };
    let font = unsafe { NSFont::systemFontOfSize_weight(size, weight) };
    let font_obj: &objc2::runtime::AnyObject = unsafe { &*(&*font as *const NSFont).cast() };
    let color_obj: &objc2::runtime::AnyObject =
        unsafe { &*(&**color as *const NSColor).cast() };
    let keys = unsafe { [objc2_app_kit::NSFontAttributeName, objc2_app_kit::NSForegroundColorAttributeName] };
    let objects = [font_obj, color_obj];
    // The caller only draws single-line labels, so no paragraph style is
    // required here.
    NSDictionary::from_slices(&keys, &objects)
}

// Keep the compiler honest about imports used only in method wrappers.
#[allow(dead_code)]
fn _unused(_options: NSStringDrawingOptions) {}
