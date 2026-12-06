//! Notification Center banners (`UNUserNotificationCenter`).
//!
//! Clicking a "saved" banner reveals the file in Finder. The click handler
//! is the center's delegate in this process, so it only works while the
//! process runs (the menu-bar app does). Notification Center needs a bundle:
//! an unbundled `cargo run` gets no banners.
use crate::shell::reveal_file;
use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::{NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{define_class, msg_send, AnyThread};
use objc2_foundation::{ns_string, NSBundle, NSDictionary, NSError, NSString, NSUUID};
use objc2_user_notifications::{
    UNAuthorizationOptions, UNMutableNotificationContent, UNNotification,
    UNNotificationPresentationOptions, UNNotificationRequest, UNNotificationResponse,
    UNUserNotificationCenter, UNUserNotificationCenterDelegate,
};
use sr_core::notices::Notice;
use sr_core::platform::Notifier;
use std::path::Path;
use std::sync::Once;

const TITLE: &str = "Screen Replay";

/// `userInfo` key holding the path a click reveals.
const PATH_KEY: &str = "path";

/// [`Notifier`] showing Notification Center banners. Failures are logged,
/// never fatal.
#[derive(Debug, Clone)]
pub struct MacNotifier {
    /// False without a bundle identifier: the center cannot be used.
    bundled: bool,
}

impl MacNotifier {
    /// Installs the click/foreground delegate and asks for permission (once
    /// per process), so the prompt shows at startup rather than mid-recording
    /// and the first notice is not lost to it. Without a bundle identifier,
    /// logs a warning once and posts nothing.
    pub fn new() -> Self {
        let bundled = NSBundle::mainBundle().bundleIdentifier().is_some();
        if bundled {
            static DELEGATE: Once = Once::new();
            DELEGATE.call_once(|| {
                let delegate = Delegate::new();
                UNUserNotificationCenter::currentNotificationCenter()
                    .setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
                // The center holds its delegate weakly; this one lives as long
                // as the process.
                std::mem::forget(delegate);
            });
            request_authorization_once(&UNUserNotificationCenter::currentNotificationCenter());
        } else {
            static WARNED: Once = Once::new();
            WARNED.call_once(|| log::warn!("no bundle identifier: notifications are off"));
        }
        Self { bundled }
    }
}

impl Default for MacNotifier {
    fn default() -> Self {
        Self::new()
    }
}

impl Notifier for MacNotifier {
    fn notify(&self, n: &Notice) {
        if !self.bundled {
            return;
        }
        let center = UNUserNotificationCenter::currentNotificationCenter();

        let content = UNMutableNotificationContent::new();
        content.setTitle(&NSString::from_str(TITLE));
        content.setBody(&NSString::from_str(&n.text()));
        // No banner sound: the app plays its own start/stop cue, and only
        // when the user enabled it.
        content.setSound(None);
        if let Some(path) = n.opens_file() {
            let path = NSString::from_str(&path.to_string_lossy());
            let info = NSDictionary::from_slices(&[ns_string!(PATH_KEY)], &[&*path]);
            // SAFETY: a dictionary of property-list objects (strings), as
            // `userInfo` requires; `NSDictionary<NSString, NSString>` is an
            // `NSDictionary`.
            unsafe { content.setUserInfo(Retained::cast_unchecked::<NSDictionary>(info).as_ref()) };
        }
        // A unique identifier, so a banner never replaces an earlier one.
        let id = NSUUID::new().UUIDString();
        let request =
            UNNotificationRequest::requestWithIdentifier_content_trigger(&id, &content, None);
        let done = RcBlock::new(|err: *mut NSError| {
            // SAFETY: the center passes a valid error or null.
            if let Some(err) = unsafe { err.as_ref() } {
                log::warn!("notification failed: {}", err.localizedDescription());
            }
        });
        center.addNotificationRequest_withCompletionHandler(&request, Some(&done));
    }
}

/// Asks for alert and sound permission, once per process. macOS shows the
/// prompt once; later requests return the stored answer.
fn request_authorization_once(center: &UNUserNotificationCenter) {
    static REQUESTED: Once = Once::new();
    REQUESTED.call_once(|| {
        let done = RcBlock::new(|granted: objc2::runtime::Bool, err: *mut NSError| {
            // SAFETY: the center passes a valid error or null.
            if let Some(err) = unsafe { err.as_ref() } {
                log::warn!("notification permission: {}", err.localizedDescription());
            } else if !granted.as_bool() {
                log::info!("notifications not allowed by the user");
            }
        });
        center.requestAuthorizationWithOptions_completionHandler(
            UNAuthorizationOptions::Alert | UNAuthorizationOptions::Sound,
            &done,
        );
    });
}

/// The path a clicked notification reveals, from its `userInfo`.
fn clicked_path(response: &UNNotificationResponse) -> Option<String> {
    let info = response.notification().request().content().userInfo();
    let value = info.objectForKey(ns_string!(PATH_KEY))?;
    value.downcast::<NSString>().ok().map(|s| s.to_string())
}

define_class!(
    // SAFETY: `NSObject` has no subclassing requirements, and `Delegate`
    // does not implement `Drop`.
    #[unsafe(super(NSObject))]
    #[name = "SRNotificationDelegate"]
    struct Delegate;

    unsafe impl NSObjectProtocol for Delegate {}

    unsafe impl UNUserNotificationCenterDelegate for Delegate {
        /// Banners also show while the app is frontmost (e.g. its settings
        /// window has focus).
        #[unsafe(method(userNotificationCenter:willPresentNotification:withCompletionHandler:))]
        fn will_present(
            &self,
            _center: &UNUserNotificationCenter,
            _notification: &UNNotification,
            completion_handler: &block2::DynBlock<dyn Fn(UNNotificationPresentationOptions)>,
        ) {
            completion_handler.call((UNNotificationPresentationOptions::Banner
                | UNNotificationPresentationOptions::Sound,));
        }

        /// A click on a notice with a file reveals it in Finder.
        #[unsafe(method(userNotificationCenter:didReceiveNotificationResponse:withCompletionHandler:))]
        fn did_receive(
            &self,
            _center: &UNUserNotificationCenter,
            response: &UNNotificationResponse,
            completion_handler: &block2::DynBlock<dyn Fn()>,
        ) {
            if let Some(path) = clicked_path(response) {
                if let Err(e) = reveal_file(Path::new(&path)) {
                    log::warn!("cannot reveal {path}: {e}");
                }
            }
            completion_handler.call(());
        }
    }
);

impl Delegate {
    fn new() -> Retained<Self> {
        // SAFETY: `init` on a fresh allocation of an `NSObject` subclass.
        unsafe { msg_send![Self::alloc(), init] }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `cargo test` binaries have no bundle; posting must be a silent no-op
    /// (`currentNotificationCenter` would raise an exception there).
    #[test]
    fn unbundled_notifier_is_noop() {
        MacNotifier::new().notify(&Notice::NoFrames);
    }
}
