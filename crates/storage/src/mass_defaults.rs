//! The Parish's Regular Presiders and Default Mass location (Decision 89).
//!
//! They are read and replaced as a whole. A replacement names the state it was
//! made from and writes nothing when that is no longer what is stored.

use domain::mass_planning::MassDefaults;
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};

use crate::parish_store::write::{WriteSteps, write};
use crate::worker::Core;
use crate::{StorageError, map_error};

/// Stored rows that the domain rules would not have written.
fn damaged() -> StorageError {
    StorageError::Sqlite("the stored parish defaults are damaged".to_owned())
}

fn read(tx: &Transaction<'_>) -> Result<MassDefaults, StorageError> {
    let mut defaults = MassDefaults::default();
    let mut statement = tx
        .prepare("SELECT position, name, is_default FROM parish_regular_presider ORDER BY position")
        .map_err(map_error)?;
    let rows = statement
        .query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, i64>(2)?,
            ))
        })
        .map_err(map_error)?;
    for (at, row) in rows.enumerate() {
        let (position, name, is_default) = row.map_err(map_error)?;
        defaults.add_presider(&name).map_err(|_| damaged())?;
        let kept = defaults.presiders().get(at) == Some(&name);
        if !kept || usize::try_from(position) != Ok(at) {
            return Err(damaged());
        }
        match is_default {
            0 => {}
            1 if defaults.default_presider().is_none() => {
                defaults.choose_default(Some(at)).map_err(|_| damaged())?;
            }
            _ => return Err(damaged()),
        }
    }
    let location = tx
        .query_row(
            "SELECT location FROM parish_default_location WHERE id = 1",
            [],
            |row| row.get::<_, String>(0),
        )
        .optional()
        .map_err(map_error)?;
    defaults
        .set_location(location.as_deref())
        .map_err(|_| damaged())?;
    if defaults.location() != location.as_deref() {
        return Err(damaged());
    }
    Ok(defaults)
}

fn replace(
    conn: &mut Connection,
    fault: &mut Option<usize>,
    expected: &MassDefaults,
    new: &MassDefaults,
) -> Result<(), StorageError> {
    let tx = conn
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(map_error)?;
    if read(&tx)? != *expected {
        return Err(StorageError::StaleParishDefaults);
    }
    let mut steps = WriteSteps::new(fault);
    write(&tx, &mut steps, "DELETE FROM parish_regular_presider", [])?;
    write(&tx, &mut steps, "DELETE FROM parish_default_location", [])?;
    for (at, name) in (0_i64..).zip(new.presiders()) {
        write(
            &tx,
            &mut steps,
            "INSERT INTO parish_regular_presider (position, name, is_default) VALUES (?1, ?2, ?3)",
            params![at, name, new.default_presider() == Some(name.as_str())],
        )?;
    }
    if let Some(location) = new.location() {
        write(
            &tx,
            &mut steps,
            "INSERT INTO parish_default_location (id, location) VALUES (1, ?1)",
            params![location],
        )?;
    }
    tx.commit().map_err(map_error)
}

impl Core {
    /// Reads the defaults, empty when none were ever saved.
    pub(crate) fn mass_defaults(&mut self) -> Result<MassDefaults, StorageError> {
        let conn = self.connection_mut()?;
        let tx = conn.transaction().map_err(map_error)?;
        read(&tx)
    }

    /// Replaces the defaults the caller read with `new`.
    pub(crate) fn replace_mass_defaults(
        &mut self,
        expected: &MassDefaults,
        new: &MassDefaults,
    ) -> Result<(), StorageError> {
        let (conn, _, fault) = self.write_parts()?;
        replace(conn, fault, expected, new)
    }
}
