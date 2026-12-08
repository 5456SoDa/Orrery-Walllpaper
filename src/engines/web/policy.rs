//! Sandbox policy for web wallpapers: which navigations are allowed and
//! which browser permissions may be granted.
//!
//! The functions here are pure so they can be unit-tested without WebView2;
//! the backend applies their decisions to the real event handlers.

use url::{Origin, Url};

/// Result of a navigation check.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NavigationDecision {
    /// The navigation stays inside the wallpaper's own origin.
    Allow,
    /// The navigation must be cancelled.
    Block,
}

/// Decide whether `target` may be navigated to from `wallpaper_root_url`.
///
/// Only the exact same origin (scheme, host and port) as the wallpaper root
/// is allowed. A subdomain is a different origin, and opaque origins such as
/// `file:`, `data:` or `javascript:` are always blocked.
pub fn decide_navigation(target: &Url, wallpaper_root_url: &Url) -> NavigationDecision {
    let target_origin = target.origin();
    let root_origin = wallpaper_root_url.origin();
    let same_origin = target_origin == root_origin;
    // Opaque origins (file:, data:, javascript:) have no scheme/host/port
    // tuple to compare, so they are blocked even if they somehow compare equal.
    if same_origin && matches!(root_origin, Origin::Tuple(..)) {
        NavigationDecision::Allow
    } else {
        NavigationDecision::Block
    }
}

/// A browser permission a web wallpaper can request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PermissionKind {
    Camera,
    Microphone,
    Geolocation,
    Notifications,
    ClipboardRead,
}

/// Which browser permissions are granted to web wallpapers.
///
/// The default denies everything: wallpapers are untrusted code.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Permissions {
    /// Camera access.
    pub camera: bool,
    /// Microphone access.
    pub microphone: bool,
    /// Location access.
    pub geolocation: bool,
    /// Desktop notifications.
    pub notifications: bool,
    /// Reading the clipboard.
    pub clipboard_read: bool,
}

/// Whether `kind` is granted by `perms`.
pub fn permission_allowed(kind: PermissionKind, perms: &Permissions) -> bool {
    match kind {
        PermissionKind::Camera => perms.camera,
        PermissionKind::Microphone => perms.microphone,
        PermissionKind::Geolocation => perms.geolocation,
        PermissionKind::Notifications => perms.notifications,
        PermissionKind::ClipboardRead => perms.clipboard_read,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use url::Url;

    fn parse(raw: &str) -> Url {
        Url::parse(raw).expect("test URL should parse")
    }

    const ALL_PERMISSIONS: [PermissionKind; 5] = [
        PermissionKind::Camera,
        PermissionKind::Microphone,
        PermissionKind::Geolocation,
        PermissionKind::Notifications,
        PermissionKind::ClipboardRead,
    ];

    #[test]
    fn same_origin_is_allowed() {
        let root = parse("https://wallpaper.local/index.html");
        let target = parse("https://wallpaper.local/assets/app.js?v=2");
        assert_eq!(decide_navigation(&target, &root), NavigationDecision::Allow);
    }

    #[test]
    fn subdomain_is_a_different_origin_and_is_blocked() {
        let root = parse("https://wallpaper.local/index.html");
        let target = parse("https://evil.wallpaper.local/index.html");
        assert_eq!(decide_navigation(&target, &root), NavigationDecision::Block);
    }

    #[test]
    fn different_port_is_blocked() {
        let root = parse("https://wallpaper.local/index.html");
        let target = parse("https://wallpaper.local:8443/index.html");
        assert_eq!(decide_navigation(&target, &root), NavigationDecision::Block);
    }

    #[test]
    fn different_scheme_is_blocked() {
        let root = parse("https://wallpaper.local/index.html");
        let target = parse("http://wallpaper.local/index.html");
        assert_eq!(decide_navigation(&target, &root), NavigationDecision::Block);
    }

    #[test]
    fn file_url_is_blocked() {
        let root = parse("https://wallpaper.local/index.html");
        let target = parse("file:///C:/Windows/System32/drivers/etc/hosts");
        assert_eq!(decide_navigation(&target, &root), NavigationDecision::Block);
    }

    #[test]
    fn javascript_url_is_blocked() {
        let root = parse("https://wallpaper.local/index.html");
        let target = parse("javascript:alert(1)");
        assert_eq!(decide_navigation(&target, &root), NavigationDecision::Block);
    }

    #[test]
    fn data_url_is_blocked() {
        let root = parse("https://wallpaper.local/index.html");
        let target = parse("data:text/html,<h1>hi</h1>");
        assert_eq!(decide_navigation(&target, &root), NavigationDecision::Block);
    }

    #[test]
    fn default_permissions_deny_every_kind() {
        let perms = Permissions::default();
        for kind in ALL_PERMISSIONS {
            assert!(
                !permission_allowed(kind, &perms),
                "{kind:?} should be denied by default"
            );
        }
    }

    #[test]
    fn each_flag_only_allows_its_own_kind() {
        let cases = [
            (
                PermissionKind::Camera,
                Permissions {
                    camera: true,
                    ..Default::default()
                },
            ),
            (
                PermissionKind::Microphone,
                Permissions {
                    microphone: true,
                    ..Default::default()
                },
            ),
            (
                PermissionKind::Geolocation,
                Permissions {
                    geolocation: true,
                    ..Default::default()
                },
            ),
            (
                PermissionKind::Notifications,
                Permissions {
                    notifications: true,
                    ..Default::default()
                },
            ),
            (
                PermissionKind::ClipboardRead,
                Permissions {
                    clipboard_read: true,
                    ..Default::default()
                },
            ),
        ];

        for (enabled, perms) in cases {
            for kind in ALL_PERMISSIONS {
                assert_eq!(
                    permission_allowed(kind, &perms),
                    kind == enabled,
                    "{kind:?} with only {enabled:?} enabled"
                );
            }
        }
    }

    #[test]
    fn camera_permission_does_not_enable_microphone() {
        let perms = Permissions {
            camera: true,
            ..Default::default()
        };
        assert!(permission_allowed(PermissionKind::Camera, &perms));
        assert!(!permission_allowed(PermissionKind::Microphone, &perms));
    }
}
