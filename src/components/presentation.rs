#[derive(Debug, Clone, PartialEq)]
pub(crate) struct DownloadProgressPresentation {
    pub percent: f64,
    pub downloaded_text: String,
    pub percent_text: String,
}

pub(crate) fn download_progress(
    downloaded_bytes: i64,
    total_bytes: Option<i64>,
    completed: bool,
    active: bool,
) -> DownloadProgressPresentation {
    let downloaded_bytes = downloaded_bytes.max(0);
    let total_bytes = total_bytes.filter(|total| *total > 0);
    let percent = if completed {
        100.0
    } else {
        total_bytes
            .map(|total| (downloaded_bytes as f64 / total as f64 * 100.0).clamp(0.0, 100.0))
            .unwrap_or_default()
    };
    let downloaded_text = total_bytes.map_or_else(
        || format_bytes(downloaded_bytes),
        |total| {
            format!(
                "{} / {}",
                format_bytes(downloaded_bytes),
                format_bytes(total)
            )
        },
    );
    let percent_text = if total_bytes.is_some() || completed {
        format!("{percent:.0}%")
    } else if active {
        "正在下载".to_owned()
    } else {
        String::new()
    };

    DownloadProgressPresentation {
        percent,
        downloaded_text,
        percent_text,
    }
}

pub(crate) fn format_bytes(bytes: i64) -> String {
    let bytes = bytes.max(0) as f64;
    const KIB: f64 = 1024.0;
    const MIB: f64 = KIB * 1024.0;
    const GIB: f64 = MIB * 1024.0;

    if bytes >= GIB {
        format!("{:.2} GiB", bytes / GIB)
    } else if bytes >= MIB {
        format!("{:.2} MiB", bytes / MIB)
    } else if bytes >= KIB {
        format!("{:.2} KiB", bytes / KIB)
    } else {
        format!("{} B", bytes as u64)
    }
}

#[cfg(test)]
mod tests {
    use super::{download_progress, format_bytes};

    #[test]
    fn formats_byte_counts_for_the_ui() {
        assert_eq!(format_bytes(-1), "0 B");
        assert_eq!(format_bytes(512), "512 B");
        assert_eq!(format_bytes(1024), "1.00 KiB");
        assert_eq!(format_bytes(1024 * 1024), "1.00 MiB");
    }

    #[test]
    fn presents_known_and_unknown_download_progress() {
        let known = download_progress(512, Some(1024), false, true);
        assert_eq!(known.percent, 50.0);
        assert_eq!(known.downloaded_text, "512 B / 1.00 KiB");
        assert_eq!(known.percent_text, "50%");

        let unknown = download_progress(512, None, false, true);
        assert_eq!(unknown.percent, 0.0);
        assert_eq!(unknown.downloaded_text, "512 B");
        assert_eq!(unknown.percent_text, "正在下载");
    }
}
