//! Tell the user that a local access request is waiting, without taking focus.
//!
//! The text is fixed. It never holds a path, an alias, an entry title, a client label or a
//! value, so nothing a client sends can reach the notification center. The window is never
//! raised or activated for a request: the notification and the dock are the only signals.
// @see docs/specs/320-approvals/spec.md [FR-1]
// @see docs/specs/320-approvals/design.md [DES-OVR]
// @see docs/specs/300-local-access/spec.md [FR-5] [NFR-1]
// @see docs/specs/300-local-access/design.md [DES-STORE]

use block2::RcBlock;
use gpui::{App, SystemNotification};
use objc2::MainThreadMarker;
use objc2::runtime::Bool;
use objc2_app_kit::NSApplication;
use objc2_foundation::{NSBundle, NSError, NSString};
use objc2_user_notifications::{UNAuthorizationOptions, UNUserNotificationCenter};

use super::ApprovalId;

/// One notification stands for every waiting request. A newer one replaces it.
const TAG: &str = "local-access-request";
const TITLE: &str = "OxideVault";
const BODY: &str = "A local access request is waiting.";

/// A request the user has not answered yet.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Waiting {
    Approval(ApprovalId),
    Project(u64),
}

/// Where a "request waiting" signal goes. Tests count calls instead of posting.
pub(crate) trait Sink {
    /// Ask the system to allow what the other two show. It returns nothing on purpose: no
    /// decision about a request depends on the answer.
    fn ask_permission(&mut self);
    /// A request arrived that has not been announced before.
    fn request_waiting(&mut self);
    /// Update the Dock count, dismissing the notification when the queue empties.
    fn pending_count(&mut self, count: usize);
}

/// Remembers which requests were announced, so each one is announced once.
#[derive(Default)]
pub(crate) struct Watch {
    known: Vec<Waiting>,
    asked: bool,
}

impl Watch {
    /// Local access was turned on. The person is at the window and is about to need the
    /// signals, so this is when the system may ask them, once in a run of the app.
    pub(crate) fn turned_on(&mut self, sink: &mut dyn Sink) {
        if !std::mem::replace(&mut self.asked, true) {
            sink.ask_permission();
        }
    }

    // @see docs/specs/320-approvals/spec.md [FR-1]
    // @see docs/specs/320-approvals/design.md [DES-OVR]
    /// Compare the waiting requests with the last look. Each new one is announced once. A
    /// request that is still waiting on a later look is not announced again.
    pub(crate) fn observe(&mut self, waiting: Vec<Waiting>, sink: &mut dyn Sink) {
        for request in &waiting {
            if !self.known.contains(request) {
                sink.request_waiting();
            }
        }
        if waiting.len() != self.known.len() {
            sink.pending_count(waiting.len());
        }
        self.known = waiting;
    }

    /// Forget every request, for when local access is turned off.
    pub(crate) fn reset(&mut self, sink: &mut dyn Sink) {
        self.observe(vec![], sink);
    }
}

/// What the app asks the system to allow. GPUI asks for alerts and sounds when it posts its
/// first notification, and not for badges. The Dock draws no badge for an app that was
/// allowed notifications without them, so the app asks for all three before that.
fn wanted() -> UNAuthorizationOptions {
    UNAuthorizationOptions::Alert | UNAuthorizationOptions::Sound | UNAuthorizationOptions::Badge
}

/// Post fixed notification text and set the Dock badge. The person can refuse either in the
/// system's settings: the card in the window does not depend on them. The badge contains
/// only the number of requests still awaiting a decision.
pub(crate) struct System<'a>(pub &'a App);

impl Sink for System<'_> {
    fn ask_permission(&mut self) {
        // The system ends a program that asks from outside an app bundle.
        if self.0.is_test() || NSBundle::mainBundle().bundleIdentifier().is_none() {
            return;
        }
        // Off the main thread, because the call can wait for the notification service.
        self.0
            .background_executor()
            .spawn(async {
                let answered = RcBlock::new(|_: Bool, _: *mut NSError| {});
                UNUserNotificationCenter::currentNotificationCenter()
                    .requestAuthorizationWithOptions_completionHandler(wanted(), &answered);
            })
            .detach();
    }

    fn request_waiting(&mut self) {
        self.0.show_system_notification(SystemNotification {
            tag: TAG.into(),
            title: TITLE.into(),
            body: BODY.into(),
            actions: vec![],
        });
    }

    fn pending_count(&mut self, count: usize) {
        if count == 0 {
            self.0.dismiss_system_notification(TAG).detach();
        }
        // GPUI's test platform has no native application or Dock tile.
        if !self.0.is_test()
            && let Some(main) = MainThreadMarker::new()
        {
            let label = (count > 0).then(|| NSString::from_str(&count.to_string()));
            NSApplication::sharedApplication(main)
                .dockTile()
                .setBadgeLabel(label.as_deref());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Count {
        asked: usize,
        posted: usize,
        badges: Vec<usize>,
    }

    impl Sink for Count {
        fn ask_permission(&mut self) {
            self.asked += 1;
        }

        fn request_waiting(&mut self) {
            self.posted += 1;
        }

        fn pending_count(&mut self, count: usize) {
            self.badges.push(count);
        }
    }

    #[test]
    fn each_new_request_is_announced_once() {
        let (mut watch, mut sink) = (Watch::default(), Count::default());
        watch.observe(vec![], &mut sink);
        assert_eq!(sink.posted, 0);
        assert!(sink.badges.is_empty());
        watch.observe(vec![Waiting::Project(1)], &mut sink);
        assert_eq!(sink.posted, 1);
        // The same request on later looks is silent.
        for _ in 0..5 {
            watch.observe(vec![Waiting::Project(1)], &mut sink);
        }
        assert_eq!(sink.posted, 1);
        watch.observe(vec![Waiting::Project(1), Waiting::Project(2)], &mut sink);
        assert_eq!(sink.posted, 2);
        // One answered and another arrived between two looks: the count stays the same,
        // and the new one is still announced.
        watch.observe(vec![Waiting::Project(2), Waiting::Project(3)], &mut sink);
        assert_eq!(sink.posted, 3);
        assert_eq!(sink.badges, [1, 2]);
        // Resolving one of two requests updates the count without a new notification.
        watch.observe(vec![Waiting::Project(3)], &mut sink);
        assert_eq!(sink.posted, 3);
        assert_eq!(sink.badges, [1, 2, 1]);
        watch.observe(vec![], &mut sink);
        assert_eq!(sink.badges, [1, 2, 1, 0]);
        watch.observe(vec![], &mut sink);
        assert_eq!(sink.badges, [1, 2, 1, 0]);
        watch.observe(vec![Waiting::Project(4)], &mut sink);
        watch.reset(&mut sink);
        assert_eq!(sink.posted, 4);
        assert_eq!(sink.badges, [1, 2, 1, 0, 1, 0]);
    }

    #[test]
    fn permission_is_asked_once_when_local_access_is_turned_on() {
        let (mut watch, mut sink) = (Watch::default(), Count::default());
        // Starting the app asks for nothing, and neither does a look at the queue.
        watch.observe(vec![], &mut sink);
        assert_eq!(sink.asked, 0);
        watch.turned_on(&mut sink);
        assert_eq!((sink.asked, sink.posted), (1, 0));
        // Turning it off and on again does not ask again.
        watch.reset(&mut sink);
        watch.turned_on(&mut sink);
        assert_eq!(sink.asked, 1);
        // What is announced does not depend on having asked, or on an answer.
        let mut unasked = (Watch::default(), Count::default());
        for (watch, sink) in [(&mut watch, &mut sink), (&mut unasked.0, &mut unasked.1)] {
            watch.observe(vec![Waiting::Project(1)], sink);
            watch.observe(vec![], sink);
            assert_eq!((sink.posted, sink.badges.as_slice()), (1, &[1, 0][..]));
        }
        assert_eq!(unasked.1.asked, 0);
    }

    #[test]
    fn badges_are_asked_for_with_alerts_and_sounds() {
        for option in [
            UNAuthorizationOptions::Alert,
            UNAuthorizationOptions::Sound,
            UNAuthorizationOptions::Badge,
        ] {
            assert!(wanted().contains(option));
        }
        // Nothing that would interrupt more than these, such as critical alerts.
        assert_eq!(wanted().bits().count_ones(), 3);
    }

    #[test]
    fn the_text_is_fixed_and_names_nothing_from_a_request() {
        for text in [TAG, TITLE, BODY] {
            assert!(!text.contains('/') && !text.contains('{') && !text.contains(':'));
        }
        assert_eq!(BODY, "A local access request is waiting.");
    }

    #[test]
    fn nothing_in_local_access_raises_or_activates_the_window() {
        // Built from parts so this test does not find itself.
        let calls = [
            ["activ", "ate("].concat(),
            ["activ", "ate_window("].concat(),
            ["osa", "script"].concat(),
        ];
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut files = vec![root.join("app.rs")];
        let mut folders = vec![root.join("access")];
        while let Some(folder) = folders.pop() {
            for item in std::fs::read_dir(&folder).expect("source folder") {
                let path = item.expect("source item").path();
                if path.is_dir() {
                    folders.push(path);
                } else if path.extension().is_some_and(|ext| ext == "rs") {
                    files.push(path);
                }
            }
        }
        assert!(files.len() > 5, "the local access sources were found");
        for path in files {
            let text = std::fs::read_to_string(&path).expect("source text");
            for call in &calls {
                assert!(!text.contains(call.as_str()), "{} calls {call}", path.display());
            }
        }
    }
}
