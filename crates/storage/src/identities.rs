//! A section or item identity belongs to one Mass template or plan forever.

use domain::mass_sections::{MassItem, MassSections, SectionError};
use rusqlite::{Transaction, params};

use crate::{StorageError, map_error};

/// The first identity new to this owner that another one has used in any
/// revision. `sql` selects the `content` of every revision not owned by `?1`;
/// canonical content spells each identity as `"id":"…"`. Identities in
/// `previous` are already the owner's.
pub(crate) fn taken<I: MassItem>(
    tx: &Transaction<'_>,
    sql: &'static str,
    own: Option<&str>,
    sections: &MassSections<I>,
    previous: Option<&MassSections<I>>,
) -> Result<Option<SectionError>, StorageError> {
    let pair = |id: String| ["\"id\":\"", &id, "\""].concat();
    let mut new = Vec::new();
    for section in sections.sections() {
        let id = section.id();
        if previous.is_none_or(|previous| previous.section(id).is_none()) {
            let error = SectionError::DuplicateSection(id);
            new.push((pair(id.to_string()), error));
        }
        for item in section.items() {
            let id = item.id();
            if previous.is_none_or(|previous| previous.item(id).is_none()) {
                let error = SectionError::DuplicateItem(id);
                new.push((pair(id.to_string()), error));
            }
        }
    }
    if new.is_empty() {
        return Ok(None);
    }
    let mut statement = tx.prepare(sql).map_err(map_error)?;
    let mut rows = statement.query(params![own]).map_err(map_error)?;
    let mut found = vec![false; new.len()];
    while let Some(row) = rows.next().map_err(map_error)? {
        // Damaged text still reserves the identities it spells.
        let Ok(bytes) = row.get_ref(0).map_err(map_error)?.as_bytes() else {
            continue;
        };
        let text = String::from_utf8_lossy(bytes);
        for (found, (pair, _)) in found.iter_mut().zip(&new) {
            *found = *found || text.contains(pair.as_str());
        }
    }
    let first = new.into_iter().zip(found).find(|(_, found)| *found);
    Ok(first.map(|((_, error), _)| error))
}
