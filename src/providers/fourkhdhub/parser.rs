        )
    {
        None
    } else {
        Some(value)
    }
}

fn is_archive(value: &str) -> bool {
    let lower = value.trim().to_ascii_lowercase();
    let path = lower.split(['?', '#']).next().unwrap_or(&lower);
    let spaced = lower.replace(['.', '_', '-'], " ");
    [
        ".zip", ".rar", ".7z", ".tar", ".tar.gz", ".tgz", ".gz", ".iso",
    ]
    .iter()
    .any(|ext| path.ends_with(ext))
        || spaced.contains("complete season")
        || spaced.contains("season pack")
}

fn is_noise_release_mirror(href: &str, label: &str) -> bool {
    if is_archive(href) {
        return true;
    }
    let lower_label = label.to_ascii_lowercase();
    if ["how to download", "watch tutorial", "telegram", "trailer"]
        .iter()
        .any(|token| lower_label.contains(token))
    {