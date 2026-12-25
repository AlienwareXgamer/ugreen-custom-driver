use max5s_proto::state::AncMode;

#[allow(dead_code)]
pub struct SmartAncController {
    last_manual_level: u8,
    pre_pause_anc: Option<AncMode>,
}

impl Default for SmartAncController {
    fn default() -> Self {
        Self::new()
    }
}

#[allow(dead_code)]
impl SmartAncController {
    pub fn new() -> Self {
        Self {
            last_manual_level: 5,
            pre_pause_anc: None,
        }
    }

    pub fn toggle_hotkey(&mut self, current: AncMode) -> AncMode {
        match current {
            AncMode::Transparency => AncMode::Manual(self.last_manual_level),
            AncMode::Manual(lvl) => {
                self.last_manual_level = lvl.clamp(1, 5);
                AncMode::Transparency
            }
            _ => AncMode::Transparency,
        }
    }

    pub fn on_media_playback_changed(&mut self, paused: bool, current: AncMode) -> Option<AncMode> {
        if paused {
            if current != AncMode::Transparency {
                self.pre_pause_anc = Some(current);
                return Some(AncMode::Transparency);
            }
            None
        } else {
            self.pre_pause_anc.take()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hotkey_and_media_pause_restore_anc() {
        let mut ctrl = SmartAncController::new();
        let next = ctrl.toggle_hotkey(AncMode::Manual(4));
        assert_eq!(next, AncMode::Transparency);
        assert_eq!(ctrl.toggle_hotkey(next), AncMode::Manual(4));

        assert_eq!(
            ctrl.on_media_playback_changed(true, AncMode::Manual(3)),
            Some(AncMode::Transparency)
        );
        assert_eq!(
            ctrl.on_media_playback_changed(false, AncMode::Transparency),
            Some(AncMode::Manual(3))
        );
    }
}
