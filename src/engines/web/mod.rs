//! Web wallpaper engine: sandbox policy for WebView2 content.

pub mod policy;

pub use policy::{
    NavigationDecision, PermissionKind, Permissions, decide_navigation, permission_allowed,
};
