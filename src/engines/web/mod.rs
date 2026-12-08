//! Web wallpaper engine: sandbox policy for WebView2 content and the
//! state machine driving the web view.

pub mod api;
pub mod engine;
pub mod policy;

pub use api::WebViewApi;
pub use engine::WebEngine;
pub use policy::{
    NavigationDecision, PermissionKind, Permissions, decide_navigation, permission_allowed,
};
