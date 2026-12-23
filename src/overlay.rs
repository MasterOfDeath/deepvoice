//! The fixed-size, click-through dictation HUD. It is a non-activating panel:
//! showing or hiding it never changes the frontmost application or the
//! focused text field. There are no interactive controls on it.

use objc2::rc::Retained;
use objc2::{AnyThread, DefinedClass, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{
    NSBackingStoreType, NSBezierPath, NSColor, NSEvent, NSFont, NSFontWeightMedium,
    NSGraphicsContext, NSLineBreakMode, NSMutableParagraphStyle, NSPanel, NSProgressIndicator,
    NSAttributedStringNSStringDrawingDeprecated, NSControlSize, NSProgressIndicatorStyle,
    NSScreen, NSStringDrawingDeprecated, NSStringDrawingOptions, NSTextAlignment, NSView,
    NSWindowCollectionBehavior, NSWindowStyleMask, NSStatusWindowLevel,
};
use objc2_foundation::{
    NSDictionary, NSObjectProtocol, NSPoint, NSRect, NSSize, NSString,
};
use std::cell::{Cell, RefCell};
use std::ptr::NonNull;

pub const WIDTH: f64 = 720.0;
pub const HEIGHT: f64 = 148.0;
const PAD_X: f64 = 30.0;
const TOP_PAD: f64 = 27.0;
const LINE_HEIGHT: f64 = 30.0;
const MAX_LINES: usize = 3;
const TEXT_WIDTH: f64 = WIDTH - 2.0 * PAD_X;
const BODY_HEIGHT: f64 = LINE_HEIGHT * MAX_LINES as f64;

#[derive(Debug)]
struct HudViewIvars {
    text: RefCell<String>,
    loading: Cell<bool>,
}

define_class!(
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "DeepVoiceHudView"]
    #[ivars = HudViewIvars]
    struct HudView;

    unsafe impl NSObjectProtocol for HudView {}

    impl HudView {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }

        #[unsafe(method(drawRect:))]
        fn draw_rect(&self, _dirty_rect: NSRect) {
            let bounds = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(WIDTH, HEIGHT));
            let panel_path = NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(bounds, 25.0, 25.0);
            let background = NSColor::colorWithSRGBRed_green_blue_alpha(0.055, 0.062, 0.086, 0.95);
            background.setFill();
            panel_path.fill();
            let border = NSColor::colorWithSRGBRed_green_blue_alpha(1.0, 1.0, 1.0, 0.13);
            border.setStroke();
            panel_path.setLineWidth(1.0);
            panel_path.stroke();

            // A tiny accent pill at the left edge: it signals that dictation
            // is live without adding any interactive control.
            let accent = NSColor::colorWithSRGBRed_green_blue_alpha(0.36, 0.62, 1.0, 0.95);
            accent.setFill();
            let accent_path = NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(
                NSRect::new(NSPoint::new(14.0, 29.0), NSSize::new(4.0, BODY_HEIGHT - 10.0)),
                2.0,
                2.0,
            );
            accent_path.fill();

            let loading = self.ivars().loading.get();
            let text = self.ivars().text.borrow().clone();

            if loading {
                // The spinner is a subview, positioned in `Overlay::set_loading`.
                // This label sits to its right, vertically centred in the HUD.
                let rect = NSRect::new(
                    NSPoint::new(294.0, (HEIGHT - LINE_HEIGHT) / 2.0),
                    NSSize::new(360.0, LINE_HEIGHT),
                );
                let text = crate::i18n::t("hud.loading");
                draw_text(&text, rect, 22.0, 0.92, false, NSTextAlignment::Left);
                return;
            }

            let rect = NSRect::new(
                NSPoint::new(PAD_X, TOP_PAD),
                NSSize::new(TEXT_WIDTH, BODY_HEIGHT),
            );
            if text.trim().is_empty() {
                let text = crate::i18n::t("hud.listening");
                draw_text(&text, rect, 22.0, 0.38, true, NSTextAlignment::Center);
                return;
            }

            // Show only complete trailing lines that fit in the three-line
            // viewport. Older lines scroll out of the HUD entirely (never a
            // half-clipped top line); the string in the worker is untouched,
            // so the complete dictation is still inserted on key release.
            let font = unsafe { NSFont::systemFontOfSize_weight(22.0, NSFontWeightMedium) };
            let color = NSColor::colorWithSRGBRed_green_blue_alpha(1.0, 1.0, 1.0, 0.96);
            let paragraph = NSMutableParagraphStyle::new();
            paragraph.setAlignment(NSTextAlignment::Left);
            paragraph.setLineBreakMode(NSLineBreakMode::ByWordWrapping);
            paragraph.setMinimumLineHeight(LINE_HEIGHT);
            paragraph.setMaximumLineHeight(LINE_HEIGHT);

            let font_obj: &objc2::runtime::AnyObject = unsafe { &*(&*font as *const NSFont).cast() };
            let color_obj: &objc2::runtime::AnyObject = unsafe { &*(&*color as *const NSColor).cast() };
            let para_obj: &objc2::runtime::AnyObject =
                unsafe { &*(&*paragraph as *const NSMutableParagraphStyle).cast() };
            let keys = unsafe {
                [
                    objc2_app_kit::NSFontAttributeName,
                    objc2_app_kit::NSForegroundColorAttributeName,
                    objc2_app_kit::NSParagraphStyleAttributeName,
                ]
            };
            let objects = [font_obj, color_obj, para_obj];
            let attrs = NSDictionary::from_slices(&keys, &objects);
            let options =
                NSStringDrawingOptions::UsesLineFragmentOrigin | NSStringDrawingOptions::UsesFontLeading;
            let measure = |candidate: &str| -> f64 {
                let ns = NSString::from_str(candidate);
                let attributed = unsafe {
                    objc2_foundation::NSAttributedString::initWithString_attributes(
                        objc2_foundation::NSAttributedString::alloc(),
                        &ns,
                        Some(&attrs),
                    )
                };
                attributed
                    .boundingRectWithSize_options(NSSize::new(TEXT_WIDTH, f64::MAX), options)
                    .size
                    .height
            };
            let total_height = measure(&text).max(LINE_HEIGHT);
            let display_text = if total_height > BODY_HEIGHT + 0.5 {
                // Candidate starts are the beginnings of words. Find the
                // longest suffix that fits in three lines, so every visible
                // line is complete and the newest text stays at the bottom.
                let mut starts = vec![0usize];
                let mut after_space = false;
                for (index, ch) in text.char_indices() {
                    if index > 0 && after_space && !ch.is_whitespace() {
                        starts.push(index);
                    }
                    after_space = ch.is_whitespace();
                }
                let mut lo = 0usize;
                let mut hi = starts.len();
                while lo < hi {
                    let mid = (lo + hi) / 2;
                    if measure(&text[starts[mid]..]) <= BODY_HEIGHT + 0.5 {
                        hi = mid;
                    } else {
                        lo = mid + 1;
                    }
                }
                // A pathological single unbreakable word may not fit at all;
                // in that case fall back to the old bottom-clip behaviour.
                let start = if lo < starts.len() {
                    starts[lo]
                } else {
                    *starts.last().unwrap_or(&0)
                };
                text[start..].to_string()
            } else {
                text.clone()
            };
            let ns = NSString::from_str(&display_text);
            let attributed = unsafe {
                objc2_foundation::NSAttributedString::initWithString_attributes(
                    objc2_foundation::NSAttributedString::alloc(),
                    &ns,
                    Some(&attrs),
                )
            };
            let total_height = measure(&display_text).max(LINE_HEIGHT);
            let visible_height = total_height.min(BODY_HEIGHT);
            let y = TOP_PAD + BODY_HEIGHT - visible_height;

            let graphics = NSGraphicsContext::currentContext().expect("drawRect has a graphics context");
            graphics.saveGraphicsState();
            let clip = NSBezierPath::bezierPathWithRect(NSRect::new(
                NSPoint::new(PAD_X, TOP_PAD),
                NSSize::new(TEXT_WIDTH, BODY_HEIGHT),
            ));
            clip.addClip();
            attributed.drawWithRect_options(
                NSRect::new(NSPoint::new(PAD_X, y), NSSize::new(TEXT_WIDTH, total_height)),
                options,
            );
            graphics.restoreGraphicsState();
        }
    }
);

impl HudView {
    fn new(mtm: objc2::MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(HudViewIvars {
            text: RefCell::new(String::new()),
            loading: Cell::new(false),
        });
        unsafe {
            msg_send![
                super(this),
                initWithFrame: NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(WIDTH, HEIGHT))
            ]
        }
    }

    pub fn set_content(&self, text: &str, loading: bool) {
        *self.ivars().text.borrow_mut() = text.to_string();
        self.ivars().loading.set(loading);
        self.setNeedsDisplay(true);
    }
}

fn draw_text(
    text: &str,
    rect: NSRect,
    size: f64,
    alpha: f64,
    centered: bool,
    alignment: NSTextAlignment,
) {
    let font = unsafe { NSFont::systemFontOfSize_weight(size, NSFontWeightMedium) };
    let color = NSColor::colorWithSRGBRed_green_blue_alpha(1.0, 1.0, 1.0, alpha);
    let paragraph = NSMutableParagraphStyle::new();
    paragraph.setAlignment(if centered { NSTextAlignment::Center } else { alignment });
    paragraph.setLineBreakMode(NSLineBreakMode::ByWordWrapping);
    let font_obj: &objc2::runtime::AnyObject = unsafe { &*(&*font as *const NSFont).cast() };
    let color_obj: &objc2::runtime::AnyObject = unsafe { &*(&*color as *const NSColor).cast() };
    let para_obj: &objc2::runtime::AnyObject =
        unsafe { &*(&*paragraph as *const NSMutableParagraphStyle).cast() };
    let keys = unsafe {
        [
            objc2_app_kit::NSFontAttributeName,
            objc2_app_kit::NSForegroundColorAttributeName,
            objc2_app_kit::NSParagraphStyleAttributeName,
        ]
    };
    let objects = [font_obj, color_obj, para_obj];
    let attrs = NSDictionary::from_slices(&keys, &objects);
    let ns = NSString::from_str(text);
    unsafe {
        ns.drawWithRect_options_attributes(
            rect,
            NSStringDrawingOptions::UsesLineFragmentOrigin | NSStringDrawingOptions::UsesFontLeading,
            Some(&attrs),
        );
    }
}

pub struct Overlay {
    panel: Retained<NSPanel>,
    view: Retained<HudView>,
    spinner: Retained<NSProgressIndicator>,
    visible: bool,
}

impl Overlay {
    pub fn new(mtm: objc2::MainThreadMarker) -> Self {
        let style = NSWindowStyleMask::Borderless | NSWindowStyleMask::NonactivatingPanel;
        let rect = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(WIDTH, HEIGHT));
        let panel = NSPanel::initWithContentRect_styleMask_backing_defer(
            NSPanel::alloc(mtm),
            rect,
            style,
            NSBackingStoreType::Buffered,
            false,
        );
        panel.setOpaque(false);
        let clear = NSColor::clearColor();
        panel.setBackgroundColor(Some(&clear));
        panel.setHasShadow(true);
        panel.setLevel(NSStatusWindowLevel);
        panel.setHidesOnDeactivate(false);
        panel.setIgnoresMouseEvents(true);
        unsafe { panel.setReleasedWhenClosed(false) };
        panel.setCollectionBehavior(
            NSWindowCollectionBehavior::CanJoinAllSpaces
                | NSWindowCollectionBehavior::FullScreenAuxiliary
                | NSWindowCollectionBehavior::IgnoresCycle,
        );

        let view = HudView::new(mtm);
        view.setWantsLayer(true);
        let spinner = NSProgressIndicator::new(mtm);
        spinner.setStyle(NSProgressIndicatorStyle::Spinning);
        spinner.setControlSize(NSControlSize::Small);
        spinner.setDisplayedWhenStopped(false);
        unsafe { spinner.setUsesThreadedAnimation(true) };
        spinner.setFrame(NSRect::new(
            NSPoint::new(262.0, (HEIGHT - 18.0) / 2.0),
            NSSize::new(18.0, 18.0),
        ));
        spinner.setHidden(true);
        view.addSubview(&spinner);
        panel.setContentView(Some(&view));
        Self {
            panel,
            view,
            spinner,
            visible: false,
        }
    }

    pub fn show(&mut self, loading: bool) {
        self.position_at_screen_center();
        self.set_loading(loading);
        if loading {
            self.view.set_content("", true);
        } else {
            self.view.set_content("", false);
        }
        // `orderFrontRegardless` deliberately does not call makeKeyOrMain.
        // The panel stays above normal windows and never activates the app.
        self.panel.orderFrontRegardless();
        self.visible = true;
    }

    pub fn hide(&mut self) {
        if self.visible {
            self.stop_spinner();
            self.panel.orderOut(None);
            self.visible = false;
        }
    }

    pub fn set_text(&mut self, text: &str) {
        self.stop_spinner();
        self.view.set_content(text, false);
    }

    /// Error banners are the one case where the HUD stays up for a few
    /// seconds after the key has been released, so the user can read what went
    /// wrong. The normal dictation/success path always hides on release.
    pub fn show_message(&mut self, text: &str) {
        self.position_at_screen_center();
        self.stop_spinner();
        self.view.set_content(text, false);
        self.panel.orderFrontRegardless();
        self.visible = true;
    }

    fn set_loading(&mut self, loading: bool) {
        if loading {
            self.spinner.setHidden(false);
            unsafe { self.spinner.startAnimation(None) };
        } else {
            self.stop_spinner();
        }
        self.view.set_content("", loading);
    }

    fn stop_spinner(&self) {
        unsafe { self.spinner.stopAnimation(None) };
        self.spinner.setHidden(true);
    }

    fn position_at_screen_center(&self) {
        let Some(mtm) = objc2::MainThreadMarker::new() else {
            return;
        };
        let screens = NSScreen::screens(mtm);
        let cursor = NSEvent::mouseLocation();
        let mut chosen = NSScreen::mainScreen(mtm);
        for screen in screens.iter() {
            if let Some(visible) = Some(screen.visibleFrame()) {
                if cursor.x >= visible.origin.x
                    && cursor.x <= visible.origin.x + visible.size.width
                    && cursor.y >= visible.origin.y
                    && cursor.y <= visible.origin.y + visible.size.height
                {
                    chosen = Some(screen);
                    break;
                }
            }
        }
        let frame = chosen
            .as_ref()
            .map(|screen| screen.visibleFrame())
            .unwrap_or(NSRect::new(
                NSPoint::new(0.0, 0.0),
                NSSize::new(1440.0, 900.0),
            ));
        let x = frame.origin.x + (frame.size.width - WIDTH) / 2.0;
        let y = frame.origin.y + 104.0;
        self.panel.setFrameOrigin(NSPoint::new(x.floor(), y.floor()));
    }
}

impl Drop for Overlay {
    fn drop(&mut self) {
        self.panel.orderOut(None);
    }
}

#[allow(dead_code)]
fn _assert_send(_: Option<NonNull<u8>>) {}
