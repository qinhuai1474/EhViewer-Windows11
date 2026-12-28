//! Background policy affects WebView resources only, never the download manager.
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::{Emitter, Manager, WebviewWindow};

#[derive(Default)]
pub(crate) struct Background(AtomicBool);

impl Background {
    fn transition(&self, hidden: bool) -> bool {
        self.0.swap(hidden, Ordering::SeqCst) != hidden
    }
}

#[tauri::command]
pub(crate) fn window_background(state: tauri::State<'_, Background>) -> bool {
    state.0.load(Ordering::SeqCst)
}

pub(crate) fn hidden(handle: &tauri::AppHandle) -> bool {
    handle
        .try_state::<Background>()
        .is_some_and(|s| s.0.load(Ordering::SeqCst))
}

pub(crate) fn sync(window: &WebviewWindow) {
    let hidden = window.is_minimized().unwrap_or(false) || !window.is_visible().unwrap_or(true);
    if !window.state::<Background>().transition(hidden) {
        return;
    }
    let _ = window.emit("window-background", hidden);
    if !hidden {
        if let Some(manager) = window.try_state::<std::sync::Arc<crate::DownloadManager>>() {
            let manager = manager.inner().clone();
            tauri::async_runtime::spawn(async move { manager.emit_changed() });
        }
    }
    #[cfg(windows)]
    let _ = window.with_webview(move |webview| {
        use webview2_com::Microsoft::Web::WebView2::Win32::{
            ICoreWebView2_19, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW,
            COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL,
        };
        use windows_core::Interface;
        // Tauri invokes this callback on the WebView's UI thread. Older runtimes
        // can still use the frontend policy without supporting this interface.
        unsafe {
            let Ok(core) = webview.controller().CoreWebView2() else {
                return;
            };
            let Ok(view) = core.cast::<ICoreWebView2_19>() else {
                return;
            };
            let target = if hidden {
                COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW
            } else {
                COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL
            };
            let _ = view.SetMemoryUsageTargetLevel(target);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_transitions_notify_and_restore() {
        let state = Background::default();
        assert!(!state.transition(false));
        assert!(state.transition(true));
        assert!(!state.transition(true));
        assert!(state.transition(false));
        assert!(!state.0.load(Ordering::SeqCst));
    }
}
