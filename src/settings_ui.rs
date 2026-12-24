//! The only app window: native AppKit settings, laid out on a scrollable
//! document. No WebView and no external UI runtime.

use crate::app::Controller;
use crate::i18n::{available_languages, t, tf};
use crate::micview::{MicListView, MicRow, ROW_HEIGHT};
use crate::perm::MicrophonePermission;
use crate::settings::{
    AppSettings, HotkeyId, InputMode, MicPreference, ModelCatalog, StyleCatalog, APP_NAME,
    UNLOAD_AFTER_EACH,
};
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSApplication, NSBackingStoreType, NSBezelStyle, NSBorderType, NSBox, NSBoxType, NSButton,
    NSCellImagePosition, NSColor, NSControlSize, NSFont, NSFontWeight, NSFontWeightRegular,
    NSFontWeightSemibold, NSImage, NSImageView, NSLineBreakMode, NSPopUpButton, NSScrollView,
    NSTextAlignment, NSTextField, NSTextView, NSView, NSWindow, NSWindowOrderingMode,
    NSWindowStyleMask,
};
use objc2_foundation::{
    NSObjectProtocol, NSPoint, NSRect, NSSize, NSString,
};

const SIDEBAR_W: f64 = 200.0;
const MAIN_W: f64 = 780.0;
const WIN_W: f64 = SIDEBAR_W + MAIN_W;
const WIN_H: f64 = 900.0;
const TOP_H: f64 = 128.0;
const FOOTER_H: f64 = 52.0;
const X: f64 = 30.0;
const RIGHT: f64 = MAIN_W - 30.0;
const WIDTH: f64 = RIGHT - X;

#[derive(Debug)]
struct FlippedIvars;

define_class!(
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "DeepVoiceDocumentView"]
    #[ivars = FlippedIvars]
    struct DocumentView;

    unsafe impl NSObjectProtocol for DocumentView {}

    impl DocumentView {
        #[unsafe(method(isFlipped))]
        fn is_flipped(&self) -> bool {
            true
        }
    }
);

impl DocumentView {
    fn new(mtm: objc2::MainThreadMarker, frame: NSRect) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(FlippedIvars);
        unsafe { msg_send![super(this), initWithFrame: frame] }
    }
}

fn any<T>(object: &T) -> &AnyObject {
    unsafe { &*(object as *const T as *const AnyObject) }
}

trait LabelText {
    fn setString(&self, value: &NSString);
}

impl LabelText for NSTextField {
    fn setString(&self, value: &NSString) {
        self.setStringValue(value);
    }
}

fn weight(bold: bool) -> NSFontWeight {
    unsafe {
        if bold {
            NSFontWeightSemibold
        } else {
            NSFontWeightRegular
        }
    }
}

fn make_label(
    mtm: objc2::MainThreadMarker,
    text: &str,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    size: f64,
    bold: bool,
    secondary: bool,
    wrap: bool,
) -> Retained<NSTextField> {
    let string = NSString::from_str(text);
    let label = NSTextField::labelWithString(&string, mtm);
    label.setFrame(NSRect::new(NSPoint::new(x, y), NSSize::new(w, h)));
    let font = unsafe { NSFont::systemFontOfSize_weight(size, weight(bold)) };
    label.setFont(Some(&font));
    let color = if secondary {
        NSColor::secondaryLabelColor()
    } else {
        NSColor::labelColor()
    };
    label.setTextColor(Some(&color));
    if wrap {
        label.setLineBreakMode(NSLineBreakMode::ByWordWrapping);
        label.setMaximumNumberOfLines(0);
        label.setUsesSingleLineMode(false);
    }
    label
}

fn make_button(
    mtm: objc2::MainThreadMarker,
    controller: &Controller,
    title: &str,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    action: objc2::runtime::Sel,
) -> Retained<NSButton> {
    let title = NSString::from_str(title);
    let button = unsafe {
        NSButton::buttonWithTitle_target_action(
            &title,
            Some(any(controller)),
            Some(action),
            mtm,
        )
    };
    button.setFrame(NSRect::new(NSPoint::new(x, y), NSSize::new(w, h)));
    button.setBezelStyle(NSBezelStyle::Push);
    button.setControlSize(NSControlSize::Regular);
    button
}

fn make_popup(
    mtm: objc2::MainThreadMarker,
    controller: &Controller,
    items: &[String],
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    action: objc2::runtime::Sel,
) -> Retained<NSPopUpButton> {
    let rect = NSRect::new(NSPoint::new(x, y), NSSize::new(w, h));
    let popup = NSPopUpButton::initWithFrame_pullsDown(NSPopUpButton::alloc(mtm), rect, false);
    for item in items {
        popup.addItemWithTitle(&NSString::from_str(item));
    }
    unsafe {
        popup.setTarget(Some(any(controller)));
        popup.setAction(Some(action));
    }
    popup.setControlSize(NSControlSize::Regular);
    popup
}

fn make_checkbox(
    mtm: objc2::MainThreadMarker,
    controller: &Controller,
    title: &str,
    checked: bool,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    action: objc2::runtime::Sel,
) -> Retained<NSButton> {
    let button = unsafe {
        NSButton::checkboxWithTitle_target_action(
            &NSString::from_str(title),
            Some(any(controller)),
            Some(action),
            mtm,
        )
    };
    button.setFrame(NSRect::new(NSPoint::new(x, y), NSSize::new(w, h)));
    button.setState(if checked { 1 } else { 0 });
    button
}

fn set_status_color(label: &NSTextField, color: &NSColor) {
    label.setTextColor(Some(color));
}

fn accent_color() -> Retained<NSColor> {
    NSColor::colorWithSRGBRed_green_blue_alpha(0.42, 0.35, 0.92, 1.0)
}

fn sidebar_color() -> Retained<NSColor> {
    NSColor::colorWithSRGBRed_green_blue_alpha(0.943, 0.936, 0.997, 1.0)
}

fn canvas_color() -> Retained<NSColor> {
    NSColor::colorWithSRGBRed_green_blue_alpha(0.960, 0.955, 0.990, 1.0)
}

fn soft_accent_color() -> Retained<NSColor> {
    NSColor::colorWithSRGBRed_green_blue_alpha(0.900, 0.870, 0.995, 1.0)
}

fn accent_ink_color() -> Retained<NSColor> {
    NSColor::colorWithSRGBRed_green_blue_alpha(0.30, 0.20, 0.66, 1.0)
}

fn border_color() -> Retained<NSColor> {
    NSColor::colorWithSRGBRed_green_blue_alpha(0.895, 0.880, 0.960, 1.0)
}

fn make_box(mtm: objc2::MainThreadMarker, frame: NSRect, radius: f64) -> Retained<NSBox> {
    let panel = NSBox::initWithFrame(NSBox::alloc(mtm), frame);
    panel.setBoxType(NSBoxType::Custom);
    panel.setBorderType(NSBorderType::NoBorder);
    panel.setBorderWidth(0.0);
    panel.setCornerRadius(radius);
    panel.setFillColor(&NSColor::whiteColor());
    panel.setContentViewMargins(NSSize::new(0.0, 0.0));
    panel
}

fn make_card(mtm: objc2::MainThreadMarker, top: f64, bottom: f64) -> Retained<NSBox> {
    let card = make_box(
        mtm,
        NSRect::new(
            NSPoint::new(X - 14.0, top - 8.0),
            NSSize::new(WIDTH + 28.0, (bottom - top) + 12.0),
        ),
        16.0,
    );
    card.setBorderType(NSBorderType::LineBorder);
    card.setBorderWidth(1.0);
    card.setBorderColor(&border_color());
    card
}

fn add(parent: &NSView, child: &NSView) {
    parent.addSubview(child);
}

fn add_symbol(button: &NSButton, name: &str, size: f64) {
    if let Some(image) = NSImage::imageWithSystemSymbolName_accessibilityDescription(
        &NSString::from_str(name),
        None,
    ) {
        image.setSize(NSSize::new(size, size));
        button.setImage(Some(&image));
        button.setImagePosition(NSCellImagePosition::ImageLeading);
    }
}

fn make_symbol_view(
    mtm: objc2::MainThreadMarker,
    name: &str,
    x: f64,
    y: f64,
    size: f64,
) -> Option<Retained<NSImageView>> {
    let image = NSImage::imageWithSystemSymbolName_accessibilityDescription(
        &NSString::from_str(name),
        None,
    )?;
    image.setSize(NSSize::new(size, size));
    let view = NSImageView::imageViewWithImage(&image, mtm);
    view.setFrame(NSRect::new(NSPoint::new(x, y), NSSize::new(size, size)));
    view.setContentTintColor(Some(&accent_color()));
    Some(view)
}

pub struct SettingsWindow {
    pub window: Retained<NSWindow>,
    root: Retained<DocumentView>,
    scroll: Retained<NSScrollView>,
    controller: Retained<Controller>,
    pub model_ids: Vec<String>,
    pub style_ids: Vec<String>,
    pub hotkey_ids: Vec<HotkeyId>,
    pub mode_ids: Vec<InputMode>,
    pub idle_minutes: Vec<u64>,
    pub language_codes: Vec<String>,
    pub model_popup: Retained<NSPopUpButton>,
    pub style_popup: Retained<NSPopUpButton>,
    pub hotkey_popup: Retained<NSPopUpButton>,
    pub mode_popup: Retained<NSPopUpButton>,
    pub idle_popup: Retained<NSPopUpButton>,
    pub language_popup: Retained<NSPopUpButton>,
    pub dict_text: Retained<NSTextView>,
    pub mic_list: Retained<MicListView>,
    mic_scroll: Retained<NSScrollView>,
    model_state: Retained<NSTextField>,
    unload_button: Retained<NSButton>,
    download_button: Retained<NSButton>,
    delete_button: Retained<NSButton>,
    smart_enabled_checkbox: Retained<NSButton>,
    smart_popup: Retained<NSPopUpButton>,
    smart_ids: Vec<String>,
    smart_state: Retained<NSTextField>,
    smart_download_button: Retained<NSButton>,
    smart_delete_button: Retained<NSButton>,
    style_summary: Retained<NSTextField>,
    current_label: Retained<NSTextField>,
    mode_hint: Retained<NSTextField>,
    mic_active: Retained<NSTextField>,
    dict_status: Retained<NSTextField>,
    show_in_menu_bar: Retained<NSButton>,
    show_in_dock: Retained<NSButton>,
    autostart_checkbox: Retained<NSButton>,
    status_label: Retained<NSTextField>,
    mic_perm_label: Retained<NSTextField>,
    ax_perm_label: Retained<NSTextField>,
    mic_perm_button: Retained<NSButton>,
    ax_perm_button: Retained<NSButton>,
    perm_summary: Retained<NSTextField>,
    tab_buttons: Vec<Retained<NSButton>>,
    tab_highlight: Retained<NSBox>,
    tab_anchors: [f64; 3],
    nav_anchors: [f64; 4],
}

impl SettingsWindow {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        mtm: objc2::MainThreadMarker,
        controller: &Retained<Controller>,
        settings: &AppSettings,
        models: &ModelCatalog,
        post_models: &ModelCatalog,
        styles: &StyleCatalog,
        model_loaded: bool,
        model_loading: bool,
        mic_permission: MicrophonePermission,
        accessibility: bool,
        active_mic: Option<&str>,
    ) -> Self {
        let root = DocumentView::new(mtm, NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(WIN_W, WIN_H)));
        let doc = DocumentView::new(mtm, NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(MAIN_W, 1400.0)));
        let mut y = 18.0;
        let main_x = SIDEBAR_W + X;

        // Fixed header + tab bar (stays above the scrolling cards).
        if let Some(mark) = make_symbol_view(mtm, "waveform", main_x, 20.0, 26.0) {
            add(&root, &mark);
        }
        let title = make_label(mtm, APP_NAME, main_x + 30.0, 16.0, 600.0, 38.0, 28.0, true, false, false);
        add(&root, &title);
        let tagline = make_label(mtm, &t("app.tagline"), main_x, 51.0, WIDTH, 20.0, 13.0, false, true, false);
        add(&root, &tagline);

        let tab_general = make_button(mtm, controller, &t("tab.general"), main_x, 82.0, 140.0, 30.0, sel!(tabGeneral:));
        let tab_voice = make_button(mtm, controller, &t("tab.voice"), main_x + 148.0, 82.0, 120.0, 30.0, sel!(tabVoice:));
        let tab_interface = make_button(mtm, controller, &t("tab.interface"), main_x + 276.0, 82.0, 145.0, 30.0, sel!(tabInterface:));
        add(&root, &tab_general);
        add(&root, &tab_voice);
        add(&root, &tab_interface);
        let tab_buttons = vec![tab_general, tab_voice, tab_interface];
        for button in &tab_buttons {
            button.setBordered(false);
        }
        let tab_highlight = make_box(mtm, tab_buttons[0].frame(), 10.0);
        tab_highlight.setFillColor(&soft_accent_color());
        root.addSubview_positioned_relativeTo(
            &tab_highlight,
            NSWindowOrderingMode::Below,
            Some(&tab_buttons[0]),
        );
        let tab_backdrop = make_box(
            mtm,
            NSRect::new(NSPoint::new(main_x, 82.0), NSSize::new(421.0, 30.0)),
            10.0,
        );
        tab_backdrop.setFillColor(&NSColor::colorWithSRGBRed_green_blue_alpha(0.945, 0.94, 0.97, 1.0));
        root.addSubview_positioned_relativeTo(
            &tab_backdrop,
            NSWindowOrderingMode::Below,
            Some(&tab_highlight),
        );
        let general_anchor = y;

        let mut section_icons: Vec<Retained<NSImageView>> = Vec::new();
        let mut heading = |symbol: &str, text: &str, y: &mut f64| -> Retained<NSTextField> {
            let line_y = *y;
            if let Some(icon) = make_symbol_view(mtm, symbol, X, line_y + 3.0, 20.0) {
                add(&doc, &icon);
                section_icons.push(icon);
            }
            let label = make_label(mtm, text, X + 30.0, line_y, WIDTH - 30.0, 28.0, 19.0, true, false, false);
            *y += 35.0;
            label
        };

        // Permissions
        let h = heading("lock.shield", &t("section.permissions"), &mut y);
        add(&doc, &h);
        let mic_name = make_label(mtm, &t("perm.microphone"), X, y, 180.0, 20.0, 13.5, true, false, false);
        let mic_perm_label = make_label(mtm, "", 218.0, y, 330.0, 20.0, 12.5, false, true, false);
        let mic_perm_button = make_button(
            mtm, controller, &t("perm.request"), RIGHT - 154.0, y - 4.0, 154.0, 28.0,
            sel!(grantMicrophone:),
        );
        add(&doc, &mic_name);
        add(&doc, &mic_perm_label);
        add(&doc, &mic_perm_button);
        y += 31.0;
        let ax_name = make_label(mtm, &t("perm.accessibility"), X, y, 180.0, 20.0, 13.5, true, false, false);
        let ax_perm_label = make_label(mtm, "", 218.0, y, 330.0, 20.0, 12.5, false, true, false);
        let ax_perm_button = make_button(
            mtm, controller, &t("perm.open_settings"), RIGHT - 154.0, y - 4.0, 154.0, 28.0,
            sel!(grantAccessibility:),
        );
        add(&doc, &ax_name);
        add(&doc, &ax_perm_label);
        add(&doc, &ax_perm_button);
        y += 29.0;
        let perm_summary = make_label(mtm, &t("perm.missing_summary"), X, y, WIDTH, 34.0, 11.5, false, true, true);
        add(&doc, &perm_summary);
        y += 39.0;
        let permissions_card = make_card(mtm, general_anchor, y);
        doc.addSubview_positioned_relativeTo(&permissions_card, NSWindowOrderingMode::Below, Some(&h));
        y += 16.0;
        let voice_anchor = y;

        // Model & style
        let h = heading("waveform", &t("section.model"), &mut y);
        add(&doc, &h);
        let model_label = make_label(mtm, &t("model.label"), X, y, 180.0, 20.0, 13.0, false, false, false);
        add(&doc, &model_label);
        let model_ids: Vec<String> = models.models.iter().map(|model| model.id.clone()).collect();
        let model_items: Vec<String> = models
            .models
            .iter()
            .map(|model| {
                if model.installed() {
                    format!("{} · {} MB", model.name, model.size_mb)
                } else {
                    format!("{} — {}", model.name, t("model.not_installed"))
                }
            })
            .collect();
        let model_popup = make_popup(mtm, controller, &model_items, 210.0, y - 3.0, RIGHT - 210.0, 28.0, sel!(modelChanged:));
        add(&doc, &model_popup);
        y += 34.0;
        let model_state = make_label(mtm, "", X, y, 250.0, 20.0, 12.5, false, true, false);
        let unload_button = make_button(mtm, controller, &t("model.unload_button"), RIGHT - 154.0, y - 4.0, 154.0, 28.0, sel!(unloadModel:));
        let download_button = make_button(mtm, controller, &t("model.download_button"), RIGHT - 310.0, y - 4.0, 148.0, 28.0, sel!(downloadModel:));
        let delete_button = make_button(mtm, controller, &t("model.delete_button"), RIGHT - 456.0, y - 4.0, 136.0, 28.0, sel!(deleteModel:));
        add(&doc, &model_state);
        add(&doc, &unload_button);
        add(&doc, &download_button);
        add(&doc, &delete_button);
        y += 34.0;
        let search_button = make_button(
            mtm,
            controller,
            &t("model.search_button"),
            X,
            y - 4.0,
            270.0,
            28.0,
            sel!(openModelSearch:),
        );
        add(&doc, &search_button);
        y += 34.0;
        let idle_label = make_label(mtm, &t("model.idle_label"), X, y, 190.0, 20.0, 13.0, false, false, false);
        add(&doc, &idle_label);
        let idle_values = [15u64, 30, 60, 0, UNLOAD_AFTER_EACH];
        let idle_items: Vec<String> = idle_values
            .iter()
            .map(|minutes| match minutes {
                15 => t("model.idle.15"),
                30 => t("model.idle.30"),
                60 => t("model.idle.60"),
                0 => t("model.idle.never"),
                _ => t("model.idle.after_each"),
            })
            .collect();
        let idle_popup = make_popup(mtm, controller, &idle_items, 210.0, y - 3.0, 240.0, 28.0, sel!(idleChanged:));
        add(&doc, &idle_popup);
        y += 35.0;
        let style_label = make_label(mtm, &t("style.label"), X, y, 180.0, 20.0, 13.0, false, false, false);
        add(&doc, &style_label);
        let style_ids: Vec<String> = styles.styles.iter().map(|style| style.id.clone()).collect();
        let style_items: Vec<String> = styles
            .styles
            .iter()
            .map(|style| {
                let localized = format!("style.{}.name", style.id);
                let translated = t(&localized);
                if translated == localized { style.name.clone() } else { translated }
            })
            .collect();
        let style_popup = make_popup(mtm, controller, &style_items, 210.0, y - 3.0, RIGHT - 210.0, 28.0, sel!(styleChanged:));
        add(&doc, &style_popup);
        y += 34.0;
        let style_summary = make_label(mtm, "", X, y, WIDTH, 20.0, 12.0, false, true, false);
        add(&doc, &style_summary);
        y += 19.0;
        let style_note = make_label(mtm, &t("style.note"), X, y, WIDTH, 38.0, 11.5, false, true, true);
        add(&doc, &style_note);
        y += 42.0;
        let model_card = make_card(mtm, voice_anchor, y);
        doc.addSubview_positioned_relativeTo(&model_card, NSWindowOrderingMode::Below, Some(&h));
        y += 16.0;
        let smart_anchor = y;

        // Smart post-processing (optional local LLM)
        let h = heading("sparkles", &t("section.smart"), &mut y);
        add(&doc, &h);
        let smart_enabled_checkbox = make_checkbox(
            mtm, controller, &t("smart.enable"), settings.smart_enabled,
            X, y, WIDTH, 22.0, sel!(smartEnabledChanged:),
        );
        add(&doc, &smart_enabled_checkbox);
        y += 25.0;
        let smart_label = make_label(mtm, &t("smart.model_label"), X, y, 180.0, 20.0, 13.0, false, false, false);
        add(&doc, &smart_label);
        let smart_ids: Vec<String> = post_models.models.iter().map(|model| model.id.clone()).collect();
        let smart_items: Vec<String> = post_models
            .models
            .iter()
            .map(|model| {
                if model.installed() {
                    format!("{} · {} MB", model.name, model.size_mb)
                } else {
                    format!("{} — {}", model.name, t("model.not_installed"))
                }
            })
            .collect();
        let smart_popup = make_popup(mtm, controller, &smart_items, 210.0, y - 3.0, RIGHT - 210.0, 28.0, sel!(smartModelChanged:));
        add(&doc, &smart_popup);
        y += 34.0;
        let smart_state = make_label(mtm, "", X, y, 280.0, 20.0, 12.5, false, true, false);
        let smart_download_button = make_button(mtm, controller, &t("smart.download_button"), RIGHT - 154.0, y - 4.0, 154.0, 28.0, sel!(downloadSmartModel:));
        let smart_delete_button = make_button(mtm, controller, &t("smart.delete_button"), RIGHT - 326.0, y - 4.0, 166.0, 28.0, sel!(deleteSmartModel:));
        add(&doc, &smart_state);
        add(&doc, &smart_download_button);
        add(&doc, &smart_delete_button);
        y += 34.0;
        let smart_hint = make_label(mtm, &t("smart.enable_hint"), X, y, WIDTH, 34.0, 11.5, false, true, true);
        add(&doc, &smart_hint);
        y += 38.0;
        let smart_note = make_label(mtm, &t("smart.note"), X, y, WIDTH, 30.0, 11.0, false, true, true);
        add(&doc, &smart_note);
        y += 36.0;
        let smart_search_button = make_button(
            mtm, controller, &t("smart.search_button"),
            X, y - 4.0, 300.0, 28.0, sel!(openSmartSearch:),
        );
        add(&doc, &smart_search_button);
        y += 34.0;
        let smart_card = make_card(mtm, smart_anchor, y);
        doc.addSubview_positioned_relativeTo(&smart_card, NSWindowOrderingMode::Below, Some(&h));
        y += 16.0;
        let input_anchor = y;

        // Input
        let h = heading("keyboard", &t("section.input"), &mut y);
        add(&doc, &h);
        let hotkey_label = make_label(mtm, &t("input.hotkey"), X, y, 180.0, 20.0, 13.0, false, false, false);
        add(&doc, &hotkey_label);
        let hotkey_ids = HotkeyId::MAC_OPTIONS.to_vec();
        let hotkey_items: Vec<String> = hotkey_ids.iter().map(|hotkey| hotkey.localized_title()).collect();
        let hotkey_popup = make_popup(mtm, controller, &hotkey_items, 210.0, y - 3.0, 265.0, 28.0, sel!(hotkeyChanged:));
        add(&doc, &hotkey_popup);
        let hotkey_hint = make_label(mtm, &t("input.hotkey_hint"), 500.0, y - 1.0, RIGHT - 500.0, 36.0, 11.5, false, true, true);
        add(&doc, &hotkey_hint);
        y += 39.0;
        let mode_label = make_label(mtm, &t("input.mode"), X, y, 180.0, 20.0, 13.0, false, false, false);
        add(&doc, &mode_label);
        let mode_ids = vec![InputMode::Hold, InputMode::DoubleTap];
        let mode_items = vec![t("mode.hold"), t("mode.double")];
        let mode_popup = make_popup(mtm, controller, &mode_items, 210.0, y - 3.0, 265.0, 28.0, sel!(modeChanged:));
        add(&doc, &mode_popup);
        let mode_hint = make_label(mtm, &mode_hint_for(InputMode::Hold), 500.0, y - 1.0, RIGHT - 500.0, 36.0, 11.5, false, true, true);
        add(&doc, &mode_hint);
        y += 39.0;
        let current_label = make_label(mtm, "", X, y, WIDTH, 20.0, 12.5, false, true, false);
        add(&doc, &current_label);
        y += 30.0;
        let input_card = make_card(mtm, input_anchor, y);
        doc.addSubview_positioned_relativeTo(&input_card, NSWindowOrderingMode::Below, Some(&h));
        y += 16.0;
        let mic_anchor = y;

        // Microphones
        let h = heading("mic", &t("section.microphone"), &mut y);
        add(&doc, &h);
        let mic_hint = make_label(mtm, &t("mic.hint"), X, y, WIDTH, 36.0, 11.5, false, true, true);
        add(&doc, &mic_hint);
        y += 41.0;
        let mic_scroll = NSScrollView::initWithFrame(
            NSScrollView::alloc(mtm),
            NSRect::new(NSPoint::new(X, y), NSSize::new(WIDTH, ROW_HEIGHT * 4.0)),
        );
        mic_scroll.setHasVerticalScroller(true);
        mic_scroll.setAutohidesScrollers(true);
        mic_scroll.setBorderType(NSBorderType::NoBorder);
        mic_scroll.setDrawsBackground(false);
        let mic_list = MicListView::new(mtm);
        mic_scroll.setDocumentView(Some(&mic_list));
        add(&doc, &mic_scroll);
        y += ROW_HEIGHT * 4.0 + 9.0;
        let mic_active = make_label(mtm, "", X, y, 440.0, 20.0, 12.5, false, true, false);
        add(&doc, &mic_active);
        let mic_up = make_button(mtm, controller, &t("mic.up"), 492.0, y - 4.0, 74.0, 28.0, sel!(micMoveUp:));
        let mic_down = make_button(mtm, controller, &t("mic.down"), 572.0, y - 4.0, 78.0, 28.0, sel!(micMoveDown:));
        let mic_refresh = make_button(mtm, controller, &t("mic.refresh"), 656.0, y - 4.0, 94.0, 28.0, sel!(refreshMicrophones:));
        add(&doc, &mic_up);
        add(&doc, &mic_down);
        add(&doc, &mic_refresh);
        y += 34.0;
        let mic_card = make_card(mtm, mic_anchor, y);
        doc.addSubview_positioned_relativeTo(&mic_card, NSWindowOrderingMode::Below, Some(&h));
        y += 16.0;
        let dict_anchor = y;

        // Dictionary
        let h = heading("book.closed", &t("section.dictionary"), &mut y);
        add(&doc, &h);
        let dict_hint = make_label(mtm, &t("dict.hint"), X, y, WIDTH, 36.0, 11.5, false, true, true);
        add(&doc, &dict_hint);
        y += 43.0;
        let dict_scroll = NSScrollView::initWithFrame(
            NSScrollView::alloc(mtm),
            NSRect::new(NSPoint::new(X, y), NSSize::new(WIDTH, 174.0)),
        );
        dict_scroll.setHasVerticalScroller(true);
        dict_scroll.setAutohidesScrollers(true);
        dict_scroll.setBorderType(NSBorderType::BezelBorder);
        dict_scroll.setDrawsBackground(true);
        let dict_text = NSTextView::initWithFrame(
            NSTextView::alloc(mtm),
            NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(WIDTH - 16.0, 170.0)),
        );
        dict_text.setRichText(false);
        dict_text.setEditable(true);
        dict_text.setSelectable(true);
        dict_text.setAutomaticQuoteSubstitutionEnabled(false);
        dict_text.setAutomaticDashSubstitutionEnabled(false);
        dict_text.setAutomaticTextReplacementEnabled(false);
        let dict_font = NSFont::systemFontOfSize(13.0);
        dict_text.setFont(Some(&dict_font));
        dict_text.setString(&NSString::from_str(&crate::settings::format_dictionary_text(&settings.replacements)));
        dict_text.setVerticallyResizable(true);
        dict_text.setHorizontallyResizable(false);
        dict_text.setMinSize(NSSize::new(0.0, 0.0));
        dict_text.setMaxSize(NSSize::new(WIDTH - 16.0, 10_000.0));
        dict_text.setAutoresizingMask(objc2_app_kit::NSAutoresizingMaskOptions::ViewWidthSizable);
        if let Some(container) = unsafe { dict_text.textContainer() } {
            container.setWidthTracksTextView(true);
            container.setContainerSize(NSSize::new(WIDTH - 16.0, 10_000.0));
        }
        dict_scroll.setDocumentView(Some(&dict_text));
        add(&doc, &dict_scroll);
        y += 184.0;
        let dict_status = make_label(mtm, &t("dict.priority"), X, y, 500.0, 20.0, 11.5, false, true, false);
        add(&doc, &dict_status);
        let dict_save = make_button(mtm, controller, &t("dict.save"), RIGHT - 160.0, y - 5.0, 160.0, 28.0, sel!(saveDictionary:));
        add(&doc, &dict_save);
        y += 35.0;
        let dictionary_card = make_card(mtm, dict_anchor, y);
        doc.addSubview_positioned_relativeTo(&dictionary_card, NSWindowOrderingMode::Below, Some(&h));
        y += 16.0;
        let interface_anchor = y;

        // Language
        let h = heading("paintbrush", &t("section.language"), &mut y);
        add(&doc, &h);
        let lang_label = make_label(mtm, &t("language.label"), X, y, 180.0, 20.0, 13.0, false, false, false);
        add(&doc, &lang_label);
        let mut language_codes = vec!["auto".to_string()];
        let mut language_items = vec![t("language.auto")];
        for (code, name) in available_languages() {
            language_codes.push(code);
            language_items.push(name);
        }
        let language_popup = make_popup(mtm, controller, &language_items, 210.0, y - 3.0, 310.0, 28.0, sel!(languageChanged:));
        add(&doc, &language_popup);
        y += 35.0;
        let lang_note = make_label(mtm, &t("language.note"), X, y, WIDTH, 35.0, 11.5, false, true, true);
        add(&doc, &lang_note);
        y += 41.0;
        let show_in_menu_bar = make_checkbox(
            mtm, controller, &t("settings.show_in_menu_bar"), settings.show_in_menu_bar,
            X, y, WIDTH, 22.0, sel!(menuBarVisibilityChanged:),
        );
        add(&doc, &show_in_menu_bar);
        y += 25.0;
        let show_in_dock = make_checkbox(
            mtm, controller, &t("settings.show_in_dock"), settings.show_in_dock,
            X, y, WIDTH, 22.0, sel!(dockVisibilityChanged:),
        );
        add(&doc, &show_in_dock);
        y += 25.0;
        let autostart_checkbox = make_checkbox(
            mtm, controller, &t("settings.autostart"), settings.autostart,
            X, y, WIDTH, 22.0, sel!(autostartChanged:),
        );
        add(&doc, &autostart_checkbox);
        y += 25.0;
        let icon_hint = make_label(mtm, &t("settings.icon_hint"), X, y, WIDTH, 34.0, 11.5, false, true, true);
        add(&doc, &icon_hint);
        y += 40.0;
        let interface_card = make_card(mtm, interface_anchor, y);
        doc.addSubview_positioned_relativeTo(&interface_card, NSWindowOrderingMode::Below, Some(&h));
        y += 16.0;
        let about_anchor = y;
        for icon in &section_icons {
            doc.addSubview_positioned_relativeTo(icon, NSWindowOrderingMode::Above, None);
        }

        // Footer
        let version = make_label(mtm, &tf("version.line", &[("version", env!("CARGO_PKG_VERSION"))]), X, y, WIDTH, 18.0, 11.0, false, true, false);
        add(&doc, &version);
        y += 20.0;
        let local = make_label(mtm, &tf("footer.local", &[("version", env!("CARGO_PKG_VERSION"))]), X, y, WIDTH, 18.0, 11.0, false, true, false);
        add(&doc, &local);
        y += 30.0;
        let doc_height = y;
        doc.setFrame(NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(MAIN_W, doc_height)));

        let scroll = NSScrollView::initWithFrame(
            NSScrollView::alloc(mtm),
            NSRect::new(
                NSPoint::new(SIDEBAR_W, TOP_H),
                NSSize::new(MAIN_W, WIN_H - TOP_H - FOOTER_H),
            ),
        );
        scroll.setHasVerticalScroller(true);
        scroll.setAutohidesScrollers(true);
        scroll.setBorderType(NSBorderType::NoBorder);
        scroll.setDrawsBackground(false);
        scroll.setDocumentView(Some(&doc));

        let window = unsafe {
            NSWindow::initWithContentRect_styleMask_backing_defer(
                NSWindow::alloc(mtm),
                NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(WIN_W, WIN_H)),
                NSWindowStyleMask::Titled | NSWindowStyleMask::Closable | NSWindowStyleMask::Miniaturizable,
                NSBackingStoreType::Buffered,
                false,
            )
        };
        window.setTitle(&NSString::from_str(APP_NAME));
        window.setBackgroundColor(Some(&canvas_color()));
        unsafe { window.setReleasedWhenClosed(false) };
        window.center();

        let sidebar = make_box(mtm, NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(SIDEBAR_W, WIN_H)), 0.0);
        sidebar.setFillColor(&sidebar_color());
        add(&root, &sidebar);

        let selected = make_box(
            mtm,
            NSRect::new(NSPoint::new(14.0, 82.0), NSSize::new(SIDEBAR_W - 28.0, 34.0)),
            10.0,
        );
        selected.setFillColor(&soft_accent_color());
        add(&root, &selected);

        let narrow = SIDEBAR_W - 40.0;
        if let Some(side_mark) = make_symbol_view(mtm, "waveform", 22.0, 30.0, 22.0) {
            add(&root, &side_mark);
        }
        let side_title = make_label(mtm, APP_NAME, 50.0, 26.0, narrow - 26.0, 30.0, 22.0, true, false, false);
        add(&root, &side_title);

        let nav_y = 88.0;
        let nav_step = 38.0;
        let nav_settings = make_button(mtm, controller, &t("nav.settings"), 18.0, nav_y, narrow, 28.0, sel!(navSettings:));
        let nav_microphone = make_button(mtm, controller, &t("nav.microphone"), 18.0, nav_y + nav_step, narrow, 28.0, sel!(navMicrophone:));
        let nav_keyboard = make_button(mtm, controller, &t("nav.keyboard"), 18.0, nav_y + nav_step * 2.0, narrow, 28.0, sel!(navKeyboard:));
        let nav_about = make_button(mtm, controller, &t("nav.about"), 18.0, nav_y + nav_step * 3.0, narrow, 28.0, sel!(navAbout:));
        add_symbol(&nav_settings, "gearshape", 15.0);
        add_symbol(&nav_microphone, "mic", 15.0);
        add_symbol(&nav_keyboard, "keyboard", 15.0);
        add_symbol(&nav_about, "info.circle", 15.0);
        for button in [&nav_settings, &nav_microphone, &nav_keyboard, &nav_about] {
            button.setBordered(false);
            button.setAlignment(NSTextAlignment::Left);
        }
        nav_settings.setContentTintColor(Some(&accent_ink_color()));
        for button in [&nav_microphone, &nav_keyboard, &nav_about] {
            button.setContentTintColor(Some(&NSColor::labelColor()));
        }
        for button in [&nav_settings, &nav_microphone, &nav_keyboard, &nav_about] {
            add(&root, button);
        }

        let status_dot = make_label(mtm, "●", 18.0, WIN_H - 38.0, 18.0, 18.0, 11.0, false, false, false);
        status_dot.setTextColor(Some(&NSColor::systemGreenColor()));
        add(&root, &status_dot);
        let status_label = make_label(mtm, &t("status.ready"), 38.0, WIN_H - 38.0, narrow - 24.0, 18.0, 12.0, false, true, false);
        add(&root, &status_label);

        let apply = make_button(mtm, controller, &t("action.apply"), WIN_W - 136.0, WIN_H - 42.0, 110.0, 30.0, sel!(applySettings:));
        apply.setBezelColor(Some(&accent_color()));
        apply.setContentTintColor(Some(&NSColor::whiteColor()));
        add(&root, &apply);

        add(&root, &scroll);
        window.setContentView(Some(&root));

        // Populate selections after the controls exist.
        select_by_value(&model_popup, &model_ids, &settings.model_id);
        select_by_value(&style_popup, &style_ids, &settings.style_id);
        let hot_index = hotkey_ids.iter().position(|id| *id == settings.hotkey).unwrap_or(0);
        hotkey_popup.selectItemAtIndex(hot_index as isize);
        let mode_index = if settings.input_mode == InputMode::DoubleTap { 1 } else { 0 };
        mode_popup.selectItemAtIndex(mode_index);
        let selected_idle = if settings.unload_after_each {
            UNLOAD_AFTER_EACH
        } else {
            settings.idle_minutes
        };
        let idle_index = idle_values.iter().position(|value| *value == selected_idle).unwrap_or(1);
        idle_popup.selectItemAtIndex(idle_index as isize);
        let lang_index = language_codes.iter().position(|code| *code == settings.language).unwrap_or(0);
        language_popup.selectItemAtIndex(lang_index as isize);
        style_summary.setString(&NSString::from_str(&style_summary_text(&style_ids.get(selected_index(&style_popup)).map(String::as_str).unwrap_or("plain"), styles)));
        current_label.setString(&NSString::from_str(&tf(
            "input.current",
            &[("hotkey", &settings.hotkey.localized_title()), ("mode", &mode_title(settings.input_mode))],
        )));

        let this = Self {
            window,
            root,
            scroll,
            controller: controller.clone(),
            model_ids,
            style_ids,
            hotkey_ids,
            mode_ids,
            idle_minutes: idle_values.to_vec(),
            language_codes,
            model_popup,
            style_popup,
            hotkey_popup,
            mode_popup,
            idle_popup,
            language_popup,
            dict_text,
            mic_list,
            mic_scroll,
            model_state,
            unload_button,
            download_button,
            delete_button,
            smart_enabled_checkbox,
            smart_popup,
            smart_ids,
            smart_state,
            smart_download_button,
            smart_delete_button,
            style_summary,
            current_label,
            mode_hint,
            mic_active,
            dict_status,
            show_in_menu_bar,
            show_in_dock,
            autostart_checkbox,
            status_label,
            mic_perm_label,
            ax_perm_label,
            mic_perm_button,
            ax_perm_button,
            perm_summary,
            tab_buttons,
            tab_highlight,
            tab_anchors: [mic_anchor, voice_anchor, interface_anchor],
            nav_anchors: [mic_anchor, mic_anchor, input_anchor, about_anchor],
        };
        this.set_permissions(mic_permission, accessibility);
        this.set_model_state(model_loaded, model_loading);
        this.set_download_ui(
            models.get(&settings.model_id).is_some_and(|model| model.installed()),
            None,
        );
        this.set_smart_ui(
            post_models
                .get(&settings.smart_model_id)
                .is_some_and(|model| model.installed()),
            None,
        );
        this.set_active_mic(active_mic);
        this.show_tab(0);
        this
    }

    pub fn show(&self, activate: bool) {
        if activate {
            let app = NSApplication::sharedApplication(objc2::MainThreadMarker::new().unwrap());
            app.activateIgnoringOtherApps(true);
            self.window.makeKeyAndOrderFront(None);
        } else {
            self.window.orderFrontRegardless();
        }
    }

    pub fn hide(&self) {
        self.window.orderOut(None);
    }

    fn set_tab_highlight(&self, selected: usize) {
        for (index, button) in self.tab_buttons.iter().enumerate() {
            if index == selected {
                button.setContentTintColor(Some(&accent_ink_color()));
            } else {
                button.setBezelColor(None);
                button.setContentTintColor(Some(&NSColor::secondaryLabelColor()));
            }
            button.setNeedsDisplay();
        }
        if let Some(button) = self.tab_buttons.get(selected) {
            self.tab_highlight.setFrame(button.frame());
        }
        self.window.displayIfNeeded();
    }

    fn scroll_to_y(&self, y: f64) {
        let clip = self.scroll.contentView();
        clip.scrollToPoint(NSPoint::new(0.0, y.max(0.0)));
        self.scroll.reflectScrolledClipView(&clip);
    }

    pub fn show_tab(&self, selected: usize) {
        if let Some(&anchor) = self.tab_anchors.get(selected) {
            self.set_tab_highlight(selected);
            self.scroll_to_y(anchor - 8.0);
        }
    }

    pub fn show_nav(&self, item: usize) {
        if let Some(&anchor) = self.nav_anchors.get(item) {
            match item {
                0 => self.set_tab_highlight(0),
                2 => self.set_tab_highlight(1),
                3 => self.set_tab_highlight(2),
                _ => {}
            }
            self.scroll_to_y(anchor - 8.0);
        }
    }

    pub fn selected_model(&self) -> Option<&String> {
        self.model_ids.get(selected_index(&self.model_popup))
    }

    pub fn selected_smart_model(&self) -> Option<&String> {
        self.smart_ids.get(selected_index(&self.smart_popup))
    }

    pub fn selected_smart_enabled(&self) -> bool {
        self.smart_enabled_checkbox.state() != 0
    }

    pub fn set_smart_enabled(&self, enabled: bool) {
        self.smart_enabled_checkbox.setState(if enabled { 1 } else { 0 });
    }

    pub fn selected_style(&self) -> Option<&String> {
        self.style_ids.get(selected_index(&self.style_popup))
    }

    pub fn selected_hotkey(&self) -> Option<HotkeyId> {
        self.hotkey_ids.get(selected_index(&self.hotkey_popup)).copied()
    }

    pub fn selected_mode(&self) -> Option<InputMode> {
        self.mode_ids.get(selected_index(&self.mode_popup)).copied()
    }

    pub fn selected_idle(&self) -> Option<u64> {
        self.idle_minutes.get(selected_index(&self.idle_popup)).copied()
    }

    pub fn selected_language(&self) -> Option<&String> {
        self.language_codes.get(selected_index(&self.language_popup))
    }

    pub fn set_status(&self, text: &str, error: bool) {
        self.status_label.setString(&NSString::from_str(text));
        let color = if error { NSColor::systemRedColor() } else { NSColor::secondaryLabelColor() };
        set_status_color(&self.status_label, &color);
    }

    pub fn set_dict_status(&self, text: &str, error: bool) {
        self.dict_status.setString(&NSString::from_str(text));
        let color = if error { NSColor::systemRedColor() } else { NSColor::secondaryLabelColor() };
        set_status_color(&self.dict_status, &color);
    }

    pub fn set_permissions(&self, mic: MicrophonePermission, accessibility: bool) {
        let (mic_text, mic_color) = match mic {
            MicrophonePermission::Authorized => (t("perm.granted"), NSColor::systemGreenColor()),
            MicrophonePermission::Denied => (t("perm.denied"), NSColor::systemRedColor()),
            MicrophonePermission::NotDetermined => (t("perm.not_determined"), NSColor::secondaryLabelColor()),
        };
        self.mic_perm_label.setString(&NSString::from_str(&mic_text));
        set_status_color(&self.mic_perm_label, &mic_color);
        self.mic_perm_button.setTitle(&NSString::from_str(&match mic {
            MicrophonePermission::Authorized => t("perm.granted"),
            MicrophonePermission::Denied => t("perm.open_settings"),
            MicrophonePermission::NotDetermined => t("perm.request"),
        }));
        self.mic_perm_button.setEnabled(mic != MicrophonePermission::Authorized);

        let (ax_text, ax_color) = if accessibility {
            (t("perm.granted"), NSColor::systemGreenColor())
        } else {
            (t("perm.denied"), NSColor::systemRedColor())
        };
        self.ax_perm_label.setString(&NSString::from_str(&ax_text));
        set_status_color(&self.ax_perm_label, &ax_color);
        self.ax_perm_button.setTitle(&NSString::from_str(&if accessibility { t("perm.granted") } else { t("perm.open_settings") }));
        self.ax_perm_button.setEnabled(!accessibility);
        self.perm_summary.setHidden(mic == MicrophonePermission::Authorized && accessibility);
    }

    pub fn set_model_state(&self, loaded: bool, loading: bool) {
        let text = if loading {
            t("model.loading")
        } else if loaded {
            t("model.loaded")
        } else {
            t("model.unloaded")
        };
        self.model_state.setString(&NSString::from_str(&text));
        self.unload_button.setEnabled(loaded || loading);
    }

    pub fn set_download_ui(&self, installed: bool, progress: Option<(u64, u64)>) {
        if let Some((done, total)) = progress {
            let percent = if total == 0 { 0 } else { (done.saturating_mul(100) / total).min(100) };
            self.download_button.setTitle(&NSString::from_str(&tf(
                "model.downloading_button",
                &[("percent", &percent.to_string())],
            )));
            self.download_button.setEnabled(false);
            self.download_button.setHidden(false);
            self.delete_button.setEnabled(false);
            self.delete_button.setHidden(true);
            self.model_popup.setEnabled(false);
        } else {
            self.model_popup.setEnabled(true);
            self.download_button.setTitle(&NSString::from_str(&t("model.download_button")));
            self.download_button.setHidden(installed);
            self.download_button.setEnabled(!installed);
            self.delete_button.setHidden(!installed);
            self.delete_button.setEnabled(installed);
        }
    }

    pub fn set_smart_ui(&self, installed: bool, progress: Option<(u64, u64)>) {
        if let Some((done, total)) = progress {
            let percent = if total == 0 { 0 } else { (done.saturating_mul(100) / total).min(100) };
            self.smart_state.setString(&NSString::from_str(&tf(
                "smart.downloading",
                &[("percent", &percent.to_string())],
            )));
            self.smart_download_button.setHidden(false);
            self.smart_download_button.setEnabled(false);
            self.smart_delete_button.setHidden(true);
            self.smart_popup.setEnabled(false);
            self.smart_enabled_checkbox.setEnabled(false);
        } else {
            self.smart_popup.setEnabled(true);
            self.smart_enabled_checkbox.setEnabled(true);
            self.smart_state.setString(&NSString::from_str(&t(if installed {
                "smart.ready"
            } else {
                "smart.not_installed"
            })));
            self.smart_download_button.setHidden(installed);
            self.smart_download_button.setEnabled(!installed);
            self.smart_delete_button.setHidden(!installed);
            self.smart_delete_button.setEnabled(installed);
        }
    }

    pub fn set_active_mic(&self, name: Option<&str>) {
        if let Some(name) = name {
            self.mic_active.setString(&NSString::from_str(&tf("mic.active", &[("name", name)])));
        } else {
            self.mic_active.setString(&NSString::from_str(""));
        }
    }

    pub fn set_microphones(&self, rows: Vec<MicRow>) {
        self.mic_list.set_rows(rows);
        self.mic_scroll.reflectScrolledClipView(&self.mic_scroll.contentView());
    }

    pub fn set_style_hint(&self, style_id: &str, styles: &StyleCatalog) {
        self.style_summary.setString(&NSString::from_str(&style_summary_text(style_id, styles)));
    }

    pub fn set_mode_hint(&self, mode: InputMode) {
        self.mode_hint
            .setString(&NSString::from_str(&mode_hint_for(mode)));
    }

    pub fn set_current_hotkey(&self, hotkey: &str, mode: InputMode) {
        self.current_label.setString(&NSString::from_str(&tf(
            "input.current",
            &[("hotkey", hotkey), ("mode", &mode_title(mode))],
        )));
    }

    pub fn selected_icon_visibility(&self) -> (bool, bool) {
        (
            self.show_in_menu_bar.state() != 0,
            self.show_in_dock.state() != 0,
        )
    }

    pub fn selected_autostart(&self) -> bool {
        self.autostart_checkbox.state() != 0
    }

    pub fn set_autostart(&self, enabled: bool) {
        self.autostart_checkbox.setState(if enabled { 1 } else { 0 });
    }

    pub fn dict_text_value(&self) -> String {
        self.dict_text.string().to_string()
    }

    pub fn set_dict_text(&self, text: &str) {
        self.dict_text.setString(&NSString::from_str(text));
    }

    pub fn focus_dict(&self) {
        self.window.makeFirstResponder(Some(&self.dict_text));
    }
}

fn selected_index(popup: &NSPopUpButton) -> usize {
    let index = popup.indexOfSelectedItem();
    if index < 0 { 0 } else { index as usize }
}

fn select_by_value(popup: &NSPopUpButton, ids: &[String], value: &str) {
    if let Some(index) = ids.iter().position(|id| id == value) {
        popup.selectItemAtIndex(index as isize);
    } else if !ids.is_empty() {
        popup.selectItemAtIndex(0);
    }
}

fn mode_title(mode: InputMode) -> String {
    match mode {
        InputMode::Hold => t("mode.hold"),
        InputMode::DoubleTap => t("mode.double"),
    }
}

fn mode_hint_for(mode: InputMode) -> String {
    match mode {
        InputMode::Hold => t("mode.hold.hint"),
        InputMode::DoubleTap => t("mode.double.hint"),
    }
}

fn style_summary_text(style_id: &str, styles: &StyleCatalog) -> String {
    let key = format!("style.{style_id}.summary");
    let translated = t(&key);
    if translated != key {
        translated
    } else {
        styles.get(style_id).map(|style| style.summary.clone()).unwrap_or_default()
    }
}

fn mic_rows(settings: &AppSettings, devices: &[crate::audio::InputDeviceInfo]) -> Vec<MicRow> {
    let default_name = devices.iter().find(|device| device.is_default).map(|device| device.name.as_str());
    let system_default_title = t("mic.system_default");
    let system_default_sub = default_name
        .map(|name| tf("mic.system_default_sub", &[("name", name)]))
        .unwrap_or_else(|| t("mic.system_default_unknown"));
    settings
        .mic_priority
        .iter()
        .map(|preference| match preference {
            MicPreference::SystemDefault => MicRow {
                preference: preference.clone(),
                title: system_default_title.clone(),
                subtitle: system_default_sub.clone(),
                present: default_name.is_some(),
                is_default: true,
            },
            MicPreference::Device { id, name } => {
                let found = devices.iter().find(|device| &device.id == id);
                let subtitle = match found {
                    Some(device) if device.is_default => t("mic.connected_default"),
                    Some(_) => t("mic.connected"),
                    None => t("mic.missing"),
                };
                MicRow {
                    preference: preference.clone(),
                    title: name.clone(),
                    subtitle,
                    present: found.is_some(),
                    is_default: found.is_some_and(|device| device.is_default),
                }
            }
        })
        .collect()
}

/// Merge priority settings with currently connected inputs. Missing devices
/// are appended in system order; existing user order is never disturbed.
pub fn merge_input_devices(settings: &mut AppSettings, devices: &[crate::audio::InputDeviceInfo]) -> bool {
    let mut changed = false;
    for device in devices {
        if !settings.mic_priority.iter().any(|pref| match pref {
            MicPreference::SystemDefault => false,
            MicPreference::Device { id, .. } => id == &device.id,
        }) {
            settings.mic_priority.push(MicPreference::Device {
                id: device.id.clone(),
                name: device.name.clone(),
            });
            changed = true;
        }
    }
    // Keep stored display names current in case the user renamed a device.
    for preference in settings.mic_priority.iter_mut() {
        if let MicPreference::Device { id, name } = preference {
            if let Some(device) = devices.iter().find(|device| &device.id == id) {
                if &device.name != name {
                    *name = device.name.clone();
                    changed = true;
                }
            }
        }
    }
    changed
}

pub fn rows_for(settings: &AppSettings, devices: &[crate::audio::InputDeviceInfo]) -> Vec<MicRow> {
    mic_rows(settings, devices)
}
