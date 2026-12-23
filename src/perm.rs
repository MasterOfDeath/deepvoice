//! Microphone and Accessibility permission helpers.

use block2::RcBlock;
use objc2_av_foundation::{
    AVAuthorizationStatus, AVCaptureDevice, AVMediaTypeAudio,
};
use std::process::Command;
use std::sync::mpsc::Sender;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MicrophonePermission {
    NotDetermined,
    Denied,
    Authorized,
}

pub fn microphone_permission() -> MicrophonePermission {
    let media_type = unsafe { AVMediaTypeAudio }.expect("AVMediaTypeAudio is always present");
    let status = unsafe { AVCaptureDevice::authorizationStatusForMediaType(media_type) };
    if status == AVAuthorizationStatus::Authorized {
        MicrophonePermission::Authorized
    } else if status == AVAuthorizationStatus::NotDetermined {
        MicrophonePermission::NotDetermined
    } else {
        MicrophonePermission::Denied
    }
}

/// Asks macOS for microphone access if the status is undetermined. The reply
/// arrives on an arbitrary queue and is sent back to the main-thread poller.
pub fn request_microphone(reply: Sender<bool>) {
    let media_type = unsafe { AVMediaTypeAudio }.expect("AVMediaTypeAudio is always present");
    let block: RcBlock<dyn Fn(objc2::runtime::Bool)> =
        RcBlock::new(move |granted: objc2::runtime::Bool| {
            let _ = reply.send(granted.as_bool());
    });
    unsafe {
        AVCaptureDevice::requestAccessForMediaType_completionHandler(media_type, &block);
    }
}

pub fn accessibility_trusted() -> bool {
    macos_accessibility_client::accessibility::application_is_trusted()
}

pub fn prompt_accessibility() -> bool {
    macos_accessibility_client::accessibility::application_is_trusted_with_prompt()
}

pub fn open_microphone_settings() {
    let _ = Command::new("/usr/bin/open")
        .arg("x-apple.systempreferences:com.apple.preference.security?Privacy_Microphone")
        .spawn();
}

pub fn open_accessibility_settings() {
    let _ = Command::new("/usr/bin/open")
        .arg("x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility")
        .spawn();
}
