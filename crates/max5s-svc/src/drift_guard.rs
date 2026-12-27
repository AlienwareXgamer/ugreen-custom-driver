use max5s_ipc::StateJournal;
use serde::Serialize;
use std::path::Path;

#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum DriftSeverity {
    Info,
    Warning,
    Critical,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DriftItem {
    pub component: String,
    pub expected: String,
    pub observed: String,
    pub severity: DriftSeverity,
    pub auto_healable: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct DriftReport {
    pub items: Vec<DriftItem>,
}

pub fn audit_stack(apo_dll_path: &Path, journal: &StateJournal) -> DriftReport {
    let mut items = Vec::new();
    if !apo_dll_path.exists() {
        items.push(DriftItem {
            component: "EFX sAPO DLL".to_string(),
            expected: format!("Present at {}", apo_dll_path.display()),
            observed: "Missing".to_string(),
            severity: DriftSeverity::Critical,
            auto_healable: false,
        });
    }
    if journal.endpoint_fx_backups.is_empty() && journal.hfp_disabled {
        items.push(DriftItem {
            component: "StateJournal Consistency".to_string(),
            expected: "Consistent HFP/FX journal".to_string(),
            observed: "HFP locked without FX backup".to_string(),
            severity: DriftSeverity::Warning,
            auto_healable: true,
        });
    }
    DriftReport { items }
}

pub fn heal_stack(
    report: &DriftReport,
    journal: &mut StateJournal,
    journal_path: &Path,
) -> Result<usize, String> {
    let mut healed = 0usize;
    for item in &report.items {
        if item.auto_healable {
            journal.hfp_disabled = false;
            healed += 1;
        }
    }
    if healed > 0 {
        journal
            .save_atomic(journal_path)
            .map_err(|e| e.to_string())?;
    }
    Ok(healed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drift_guard_detects_missing_apo_and_heals_journal() {
        let dir = std::env::temp_dir().join("max5s_drift_test");
        let _ = std::fs::create_dir_all(&dir);
        let jpath = dir.join("state_journal.json");
        let mut journal = StateJournal {
            hfp_disabled: true,
            ..Default::default()
        };

        let report = audit_stack(Path::new(r"C:\nonexistent\max5s_eq_apo.dll"), &journal);
        assert_eq!(report.items.len(), 2);

        let healed = heal_stack(&report, &mut journal, &jpath).expect("heal ok");
        assert_eq!(healed, 1);
        assert!(!journal.hfp_disabled);

        let _ = std::fs::remove_file(&jpath);
    }
}
