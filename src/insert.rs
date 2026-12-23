//! Insert the completed dictation into whatever app has focus. The HUD never
//! takes focus. On macOS we first try to type the text directly into the
//! frontmost process with synthetic Unicode key events (no pasteboard at all).
//! Only if that path cannot be prepared do we temporarily put text on the
//! pasteboard, post Cmd+V, and restore the previous clipboard on a later tick.

use objc2::runtime::ProtocolObject;
use objc2_app_kit::{
    NSPasteboard, NSPasteboardType, NSPasteboardTypeString, NSPasteboardWriting, NSPasteboardItem,
    NSWorkspace,
};
use objc2_core_graphics::{
    CGEvent, CGEventFlags, CGEventSource, CGEventSourceStateID, CGEventTapLocation,
};
use objc2_foundation::{NSArray, NSData, NSString};
use std::cell::RefCell;
use std::time::{Duration, Instant};

struct PendingRestore {
    due: Instant,
    change_count: isize,
    saved: Vec<SavedItem>,
}

/// Clipboard contents copied out of the original NSPasteboardItem objects.
/// Keeping references to the old items and writing them back after
/// clearContents made `writeObjects` hang (and left the clipboard empty).
/// Owned type/data pairs are safe to recreate later.
struct SavedItem {
    entries: Vec<(objc2::rc::Retained<NSPasteboardType>, objc2::rc::Retained<NSData>)>,
}

thread_local! {
    static PENDING_RESTORE: RefCell<Option<PendingRestore>> = const { RefCell::new(None) };
}

/// Called from the main-thread tick. We MUST return to the run loop right
/// after posting Cmd+V: our session-level hotkey event tap is serviced by that
/// same run loop, and a sleep here would hold the synthetic key events until
/// after we restored the clipboard (which is exactly why paste silently did
/// nothing). The clipboard is restored from a later tick instead.
pub fn poll_restore() {
    let due = PENDING_RESTORE.with(|pending| {
        pending
            .borrow()
            .as_ref()
            .map(|job| job.due)
    });
    let Some(due) = due else {
        return;
    };
    if Instant::now() < due {
        return;
    }
    let job = PENDING_RESTORE.with(|pending| pending.borrow_mut().take());
    if let Some(job) = job {
        let pasteboard = NSPasteboard::generalPasteboard();
        if pasteboard.changeCount() == job.change_count {
            pasteboard.clearContents();
            restore_snapshot(&pasteboard, &job.saved);
            eprintln!("DeepVoice paste: clipboard restored");
        } else {
            eprintln!("DeepVoice paste: clipboard changed by another app; not restoring");
        }
    }
}

pub fn paste_text(text: &str) {
    if text.is_empty() {
        return;
    }
    let frontmost_app = NSWorkspace::sharedWorkspace().frontmostApplication();
    let frontmost = frontmost_app
        .as_ref()
        .map(|app| {
            let name = app
                .localizedName()
                .map(|name| name.to_string())
                .unwrap_or_default();
            let bundle = app
                .bundleIdentifier()
                .map(|id| id.to_string())
                .unwrap_or_default();
            format!("{name} [{bundle}]")
        })
        .unwrap_or_else(|| "(none)".into());
    eprintln!(
        "DeepVoice paste: start chars={} frontmost={}",
        text.chars().count(),
        frontmost
    );
    let post_event_access = unsafe { objc2_core_graphics::CGPreflightPostEventAccess() };
    eprintln!("DeepVoice paste: preflightPostEventAccess={post_event_access}");

    // Direct Unicode typing, like FluidVoice's first insertion path: no
    // pasteboard, no Cmd+V, so the user's clipboard is never overwritten.
    // Posting to the frontmost PID also bypasses our session event tap, so
    // the run loop doesn't have to relay these events.
    if std::env::var("DEEPVOICE_FORCE_CLIPBOARD_INSERT").ok().as_deref() != Some("1") {
        if let Some(pid) = frontmost_app.as_ref().map(|app| app.processIdentifier()) {
            match post_unicode_to_pid(pid, text) {
                Some(chunks) => {
                    eprintln!(
                        "DeepVoice insert: direct Unicode posted pid={pid} chunks={chunks}"
                    );
                    return;
                }
                None => eprintln!(
                    "DeepVoice insert: could not create Unicode events; falling back to clipboard"
                ),
            }
        } else {
            eprintln!("DeepVoice insert: no frontmost app; falling back to clipboard");
        }
    }

    let pasteboard = NSPasteboard::generalPasteboard();
    let saved: Vec<SavedItem> = pasteboard
        .pasteboardItems()
        .map(|items| {
            items
                .iter()
                .map(|item| {
                    let types = item.types();
                    let entries = types
                        .iter()
                        .filter_map(|kind| {
                            item.dataForType(&kind)
                                .map(|data| (kind.clone(), data))
                        })
                        .collect();
                    SavedItem { entries }
                })
                .filter(|item| !item.entries.is_empty())
                .collect()
        })
        .unwrap_or_default();

    pasteboard.clearContents();
    let ns_text = NSString::from_str(text);
    let string_type = unsafe { NSPasteboardTypeString };
    let ok = pasteboard.setString_forType(&ns_text, string_type);
    if !ok {
        eprintln!("DeepVoice paste: could not write the pasteboard");
        return;
    }
    let our_change_count = pasteboard.changeCount();
    eprintln!("DeepVoice paste: clipboard set changeCount={our_change_count}");

    // Post Cmd+V to the HID stream. Accessibility is required and is checked
    // before recording starts; if it was revoked, the event is simply ignored.
    // Match a real left-Command chord: maskCommand alone is not enough for
    // some toolkits (Flutter, Chromium, Electron) which also inspect the
    // device-dependent left-Command bit. Combined-session state + the session
    // tap location avoids changing the physical HID modifier state.
    let source = CGEventSource::new(CGEventSourceStateID::CombinedSessionState);
    let source_ref = source.as_ref().map(|source| &**source);
    const NX_DEVICELCMDKEYMASK: u64 = 0x0000_0008;
    let flags = CGEventFlags(CGEventFlags::MaskCommand.0 | NX_DEVICELCMDKEYMASK);
    let down_posted = if let Some(down) = CGEvent::new_keyboard_event(source_ref, 9, true) {
        CGEvent::set_flags(Some(&down), flags);
        CGEvent::post(CGEventTapLocation::SessionEventTap, Some(&down));
        true
    } else {
        false
    };
    let up_posted = if let Some(up) = CGEvent::new_keyboard_event(source_ref, 9, false) {
        CGEvent::set_flags(Some(&up), flags);
        CGEvent::post(CGEventTapLocation::SessionEventTap, Some(&up));
        true
    } else {
        false
    };
    eprintln!("DeepVoice paste: Cmd+V posted down={down_posted} up={up_posted}");
    // Clipboard readers in Chromium/Electron and sandboxed apps can be a
    // little asynchronous. Keep our text available long enough; the main tick
    // restores it after this delay, once the synthetic events have passed
    // through the hotkey event tap.
    PENDING_RESTORE.with(|pending| {
        *pending.borrow_mut() = Some(PendingRestore {
            due: Instant::now() + Duration::from_millis(800),
            change_count: our_change_count,
            saved,
        });
    });
}

const DIRECT_CHUNK_UTF16: usize = 200;

fn unicode_chunk_end(units: &[u16], start: usize) -> usize {
    let mut end = (start + DIRECT_CHUNK_UTF16).min(units.len());
    if end < units.len()
        && end > start
        && (0xD800..=0xDBFF).contains(&units[end - 1])
        && (0xDC00..=0xDFFF).contains(&units[end])
    {
        end -= 1;
    }
    end.max(start + 1).min(units.len())
}

fn post_unicode_to_pid(pid: i32, text: &str) -> Option<usize> {
    let units: Vec<u16> = text.encode_utf16().collect();
    if units.is_empty() {
        return Some(0);
    }
    let source = CGEventSource::new(CGEventSourceStateID::CombinedSessionState);
    let source_ref = source.as_ref().map(|source| &**source);
    let mut start = 0;
    let mut chunks = 0;
    while start < units.len() {
        let end = unicode_chunk_end(&units, start);
        let down = CGEvent::new_keyboard_event(source_ref, 0, true)?;
        let up = CGEvent::new_keyboard_event(source_ref, 0, false)?;
        unsafe {
            objc2_core_graphics::CGEvent::keyboard_set_unicode_string(
                Some(&down),
                (end - start) as _,
                units[start..].as_ptr(),
            );
            objc2_core_graphics::CGEvent::keyboard_set_unicode_string(
                Some(&up),
                (end - start) as _,
                units[start..].as_ptr(),
            );
        }
        objc2_core_graphics::CGEvent::post_to_pid(pid, Some(&down));
        objc2_core_graphics::CGEvent::post_to_pid(pid, Some(&up));
        start = end;
        chunks += 1;
    }
    Some(chunks)
}

fn restore_snapshot(pasteboard: &NSPasteboard, saved: &[SavedItem]) {
    if saved.is_empty() {
        return;
    }
    let items: Vec<_> = saved
        .iter()
        .map(|saved_item| {
            let item = NSPasteboardItem::new();
            for (kind, data) in &saved_item.entries {
                item.setData_forType(data, kind);
            }
            item
        })
        .collect();
    let array = NSArray::from_retained_slice(&items);
    // `NSArray` is type-erased at runtime; NSPasteboardItem conforms to
    // NSPasteboardWriting. Casting the generic parameter is the only way to
    // express that imported Objective-C covariance in Rust.
    let writing: &NSArray<ProtocolObject<dyn NSPasteboardWriting>> = unsafe {
        &*(&*array as *const NSArray<NSPasteboardItem>
            as *const NSArray<ProtocolObject<dyn NSPasteboardWriting>>)
    };
    pasteboard.writeObjects(writing);
}
