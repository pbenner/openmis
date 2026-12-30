use super::*;

pub(super) fn entries(
    code: &str,
    location: &str,
    entries: Vec<PathinfoEntry>,
) -> Result<Vec<PathinfoEntry>, MutationError> {
    if code.is_empty()
        || code.chars().count() > 60
        || code.chars().any(char::is_control)
        || code.contains('/')
        || location.chars().count() > 1000
        || entries.is_empty()
        || entries.len() > 16_384
    {
        return Err(MutationError::Invalid);
    }
    super::super::layout::relative(location, false).map_err(|_| MutationError::Invalid)?;
    super::super::layout::relative(code, false).map_err(|_| MutationError::Invalid)?;
    let mut by_path = BTreeMap::new();
    let mut bytes = 0usize;
    for entry in entries {
        super::super::layout::relative(&entry.path, true).map_err(|_| MutationError::Invalid)?;
        if entry.path.chars().count() > 1000
            || entry.path.chars().any(char::is_control)
            || entry.size_bytes > i64::MAX as u64
            || entry.directory == entry.crc32.is_some()
            || chrono::DateTime::from_timestamp_millis(entry.modified_unix_millis).is_none()
            || entry.modified_unix_millis < 0
        {
            return Err(MutationError::Invalid);
        }
        bytes = bytes
            .checked_add(entry.path.len() + 256)
            .ok_or(MutationError::Invalid)?;
        if bytes > 8_388_608 || by_path.insert(entry.path.clone(), entry).is_some() {
            return Err(MutationError::Invalid);
        }
    }
    if by_path.get("").is_none_or(|entry| !entry.directory) {
        return Err(MutationError::Invalid);
    }
    let mut sizes: BTreeMap<&str, u64> = BTreeMap::new();
    for entry in by_path.values().filter(|e| !e.path.is_empty()) {
        let parent = entry.path.rsplit_once('/').map_or("", |(p, _)| p);
        if by_path.get(parent).is_none_or(|e| !e.directory) {
            return Err(MutationError::Invalid);
        }
        if !entry.directory {
            let root = sizes.entry("").or_default();
            *root = root
                .checked_add(entry.size_bytes)
                .ok_or(MutationError::Invalid)?;
            for (index, _) in entry.path.match_indices('/') {
                let size = sizes.entry(&entry.path[..index]).or_default();
                *size = size
                    .checked_add(entry.size_bytes)
                    .ok_or(MutationError::Invalid)?;
            }
        }
    }
    if by_path
        .values()
        .filter(|e| e.directory)
        .any(|e| e.size_bytes != sizes.get(e.path.as_str()).copied().unwrap_or(0))
    {
        return Err(MutationError::Invalid);
    }
    // The pinned native index allocates directories before regular files.
    let mut result: Vec<_> = by_path.into_values().collect();
    result.sort_by(|a, b| (!a.directory, &a.path).cmp(&(!b.directory, &b.path)));
    Ok(result)
}
