//! Shared release selection, verified download and Windows installer handoff.
mod handoff;
mod release;
mod staging;

pub use handoff::{InstallProcess, UPDATE_EXIT_CODE, arm_install};
pub use release::{
    GITHUB_REPO_URL, UpdateCheckResult, build_direct_http_client, build_update_http_client,
    check_for_updates,
};
pub use staging::{DownloadProgress, DownloadTarget, prepare, prepared_version};

/// Consults the operating system's connectivity state without sending a request.
pub fn network_available() -> bool {
    #[cfg(windows)]
    {
        use windows::Win32::{
            Networking::NetworkListManager::{
                INetworkListManager, NLM_CONNECTIVITY_DISCONNECTED, NetworkListManager,
            },
            System::Com::{
                CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
            },
        };
        // Query on a worker. If the local service is unavailable, let the HTTP check decide.
        unsafe {
            if CoInitializeEx(None, COINIT_MULTITHREADED).is_err() {
                return true;
            }
            let available =
                CoCreateInstance::<_, INetworkListManager>(&NetworkListManager, None, CLSCTX_ALL)
                    .and_then(|manager| manager.GetConnectivity())
                    .map_or(true, |flags| flags != NLM_CONNECTIVITY_DISCONNECTED);
            CoUninitialize();
            available
        }
    }
    #[cfg(not(windows))]
    true
}
