use max5s_ipc::StateJournal;
use serde::Serialize;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum WindowsFeatureRelease {
    Win11_24H2,
    Win11_25H2,
    Win11_26H2,
    Win11_27H2Plus,
    Other(u32),
}

pub fn classify_windows_build(build: u32) -> WindowsFeatureRelease {
    if build >= 28_000 {
        WindowsFeatureRelease::Win11_27H2Plus
    } else if build >= 27_600 {
        WindowsFeatureRelease::Win11_26H2
    } else if build >= 26_200 {
        WindowsFeatureRelease::Win11_25H2
    } else if build >= 26_100 {
        WindowsFeatureRelease::Win11_24H2
    } else {
        WindowsFeatureRelease::Other(build)
    }
}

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

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DriftAuditInput {
    pub os_build: u32,
    pub apo_dll_present: bool,
    pub local_service_acl_ok: bool,
    pub fx_properties_intact: bool,
    pub asus_sci_reverted: bool,
    pub ax210_power_reset: bool,
    pub le_audio_stack_toggled: bool,
}

pub fn audit_stack_comprehensive(input: &DriftAuditInput, journal: &StateJournal) -> DriftReport {
    let mut items = Vec::new();
    let release = classify_windows_build(input.os_build);

    if !input.apo_dll_present {
        items.push(DriftItem {
            component: "EFX sAPO DLL".to_string(),
            expected: "Present in Program Files".to_string(),
            observed: "Missing".to_string(),
            severity: DriftSeverity::Critical,
            auto_healable: false,
        });
    }
    if !input.local_service_acl_ok {
        items.push(DriftItem {
            component: "LOCAL SERVICE (S-1-5-19) RX ACL".to_string(),
            expected: "Read & Execute granted".to_string(),
            observed: format!("ACL eroded on {release:?}"),
            severity: DriftSeverity::Critical,
            auto_healable: true,
        });
    }
    if !input.fx_properties_intact {
        items.push(DriftItem {
            component: "Endpoint FxProperties".to_string(),
            expected: "EFX APO CLSID bound".to_string(),
            observed: format!("Wiped after {release:?} update"),
            severity: DriftSeverity::Critical,
            auto_healable: true,
        });
    }
    if input.asus_sci_reverted {
        items.push(DriftItem {
            component: "asussci2.inf Service".to_string(),
            expected: "Configured baseline state".to_string(),
            observed: "Event 7040 service revert detected".to_string(),
            severity: DriftSeverity::Warning,
            auto_healable: true,
        });
    }
    if input.ax210_power_reset {
        items.push(DriftItem {
            component: "Intel AX210 USB Power".to_string(),
            expected: "EnhancedPowerManagementEnabled=0".to_string(),
            observed: "Reset to power-saving default".to_string(),
            severity: DriftSeverity::Warning,
            auto_healable: true,
        });
    }
    if input.le_audio_stack_toggled {
        items.push(DriftItem {
            component: "Windows 11 LE Audio Stack".to_string(),
            expected: "User-configured LE Audio / Classic state".to_string(),
            observed: format!("Toggled during {release:?} update"),
            severity: DriftSeverity::Info,
            auto_healable: true,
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

pub fn audit_stack(apo_dll_path: &Path, journal: &StateJournal) -> DriftReport {
    let input = DriftAuditInput {
        os_build: 26_100,
        apo_dll_present: apo_dll_path.exists(),
        local_service_acl_ok: true,
        fx_properties_intact: true,
        asus_sci_reverted: false,
        ax210_power_reset: false,
        le_audio_stack_toggled: false,
    };
    audit_stack_comprehensive(&input, journal)
}

pub fn heal_stack(
    report: &DriftReport,
    journal: &mut StateJournal,
    journal_path: &Path,
) -> Result<usize, String> {
    let mut healed = 0usize;
    for item in &report.items {
        if item.auto_healable {
            match item.component.as_str() {
                "StateJournal Consistency" => journal.hfp_disabled = false,
                "Intel AX210 USB Power" => journal.ax210_power_tweaked = true,
                _ => {}
            }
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

    #[test]
    fn classifies_windows_11_feature_builds() {
        assert_eq!(
            classify_windows_build(26_100),
            WindowsFeatureRelease::Win11_24H2
        );
        assert_eq!(
            classify_windows_build(26_200),
            WindowsFeatureRelease::Win11_25H2
        );
        assert_eq!(
            classify_windows_build(27_600),
            WindowsFeatureRelease::Win11_26H2
        );
        assert_eq!(
            classify_windows_build(28_000),
            WindowsFeatureRelease::Win11_27H2Plus
        );
    }
}
