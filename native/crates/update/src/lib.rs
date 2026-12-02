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
