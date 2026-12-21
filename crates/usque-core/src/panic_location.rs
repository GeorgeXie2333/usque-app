//! Privacy-preserving panic source labels.
//!
//! Release builds use `panic = "abort"`: a panic terminates the process and
//! `catch_unwind` fallbacks never run. A panic hook is the last point where the
//! source location can be recorded. Workspace sources already compile with
//! repository-relative paths; dependency and standard-library paths are
//! absolute paths on the build machine. Reduce every path to the part that
//! identifies the source file, never a host directory or account name.

const MAX_LABEL_CHARS: usize = 160;
const MAX_THREAD_CHARS: usize = 48;

/// Returns a repository-, crate- or library-relative source path.
pub fn source_label(file: &str) -> String {
    let normalized = file.replace('\\', "/");
    let relative = if let Some((_, rest)) = normalized.split_once("/registry/src/") {
        // `<index>/<crate>-<version>/src/...`: drop the registry index.
        after_first_segment(rest)
    } else if let Some((_, rest)) = normalized.split_once("/rustc/") {
        // `/rustc/<commit>/library/...` from the precompiled standard library.
        after_first_segment(rest)
    } else if !is_absolute(&normalized) {
        normalized.as_str()
    } else if let Some(index) = ["/crates/", "/third_party/", "/apps/"]
        .iter()
        .filter_map(|anchor| normalized.rfind(anchor))
        .max()
    {
        &normalized[index + 1..]
    } else {
        normalized.rsplit('/').next().unwrap_or_default()
    };
    let label = relative
        .chars()
        .filter(|character| character.is_ascii_graphic())
        .take(MAX_LABEL_CHARS)
        .collect::<String>();
    if label.is_empty() {
        "unknown".to_owned()
    } else {
        label
    }
}

/// Thread names are assigned by code; reject anything outside that alphabet.
pub fn thread_label(name: Option<&str>) -> &str {
    match name {
        Some(name)
            if !name.is_empty()
                && name.len() <= MAX_THREAD_CHARS
                && name.bytes().all(|byte| {
                    byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.')
                }) =>
        {
            name
        }
        Some(_) => "other",
        None => "unnamed",
    }
}

fn after_first_segment(path: &str) -> &str {
    path.split_once('/').map_or(path, |(_, rest)| rest)
}

fn is_absolute(path: &str) -> bool {
    let bytes = path.as_bytes();
    path.starts_with('/')
        || (bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workspace_paths_stay_repository_relative() {
        assert_eq!(
            source_label("crates/usque-agent/src/main.rs"),
            "crates/usque-agent/src/main.rs"
        );
        assert_eq!(
            source_label(r"crates\usque-agent\src\windows\server.rs"),
            "crates/usque-agent/src/windows/server.rs"
        );
        assert_eq!(
            source_label("/home/someone/dev/usque-app/crates/usque-core/src/lib.rs"),
            "crates/usque-core/src/lib.rs"
        );
        assert_eq!(
            source_label(r"C:\Users\someone\usque-app\third_party\smoltcp-0.14.0\src\lib.rs"),
            "third_party/smoltcp-0.14.0/src/lib.rs"
        );
    }

    #[test]
    fn dependency_and_library_paths_drop_build_host_directories() {
        assert_eq!(
            source_label(
                r"C:\Users\runneradmin\.cargo\registry\src\index.crates.io-1949cf8c6b5b557f\tokio-1.54.2\src\runtime\park.rs"
            ),
            "tokio-1.54.2/src/runtime/park.rs"
        );
        assert_eq!(
            source_label(
                "/home/someone/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/jni-0.22.4/src/env.rs"
            ),
            "jni-0.22.4/src/env.rs"
        );
        assert_eq!(
            source_label("/rustc/0123456789abcdef/library/core/src/option.rs"),
            "library/core/src/option.rs"
        );
        assert_eq!(
            source_label("/opt/private/build/generated.rs"),
            "generated.rs"
        );
        assert_eq!(source_label(r"D:\private\generated.rs"), "generated.rs");
    }

    #[test]
    fn labels_are_bounded_printable_ascii() {
        assert_eq!(source_label(""), "unknown");
        assert_eq!(source_label("crates/a b/\u{e9}.rs"), "crates/ab/.rs");
        assert_eq!(source_label(&"a".repeat(400)).len(), MAX_LABEL_CHARS);
    }

    #[test]
    fn thread_labels_accept_only_code_assigned_names() {
        assert_eq!(
            thread_label(Some("tokio-runtime-worker")),
            "tokio-runtime-worker"
        );
        assert_eq!(thread_label(Some("proton-control")), "proton-control");
        assert_eq!(thread_label(Some("user name")), "other");
        assert_eq!(thread_label(Some(&"x".repeat(49))), "other");
        assert_eq!(thread_label(Some("")), "other");
        assert_eq!(thread_label(None), "unnamed");
    }
}
