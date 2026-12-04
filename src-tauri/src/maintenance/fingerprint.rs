use std::path::Path;

/// Decodes up to `max_duration_secs` (typically 120s) of raw audio samples using Symphonia,
/// and computes the standard Chromaprint acoustic fingerprint hash.
pub fn generate_fingerprint_for_file<P: AsRef<Path>>(
    path: P,
    max_duration_secs: u32,
) -> Result<(String, i32), String> {
    crate::fingerprint::generate_fingerprint_cancellable(path, max_duration_secs, || false)
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skips_dsd_extensions_before_opening_file() {
        for ext in ["dsf", "DSF", "dff", "dsdiff"] {
            let err = generate_fingerprint_for_file(format!("nonexistent_track.{}", ext), 120)
                .expect_err("DSD files should fail early before file open / Symphonia probe");
            assert!(
                err.contains("Native DSD format"),
                "unexpected error for .{}: {}",
                ext,
                err
            );
        }
    }
}
