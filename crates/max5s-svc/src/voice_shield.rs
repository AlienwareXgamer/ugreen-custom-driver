use max5s_proto::state::TransportLink;

#[allow(dead_code)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VoiceShieldAction {
    EnforceStereoLock,
    WarnNoSecondaryMic,
}

#[allow(dead_code)]
pub fn is_voice_app(exe_name: &str) -> bool {
    exe_name.eq_ignore_ascii_case("Discord.exe")
        || exe_name.eq_ignore_ascii_case("Teams.exe")
        || exe_name.eq_ignore_ascii_case("ms-teams.exe")
        || exe_name.eq_ignore_ascii_case("Zoom.exe")
}

#[allow(dead_code)]
pub fn evaluate_voice_session(
    exe_name: &str,
    link: TransportLink,
    hfp_disabled: bool,
    has_secondary_mic: bool,
) -> Option<VoiceShieldAction> {
    if !is_voice_app(exe_name) || link != TransportLink::Bluetooth {
        return None;
    }
    if !hfp_disabled {
        return Some(VoiceShieldAction::EnforceStereoLock);
    }
    if !has_secondary_mic {
        return Some(VoiceShieldAction::WarnNoSecondaryMic);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discord_triggers_stereo_lock_only_on_bt() {
        assert_eq!(
            evaluate_voice_session("Discord.exe", TransportLink::Bluetooth, false, true),
            Some(VoiceShieldAction::EnforceStereoLock)
        );
        assert_eq!(
            evaluate_voice_session("Discord.exe", TransportLink::UsbC, false, true),
            None
        );
        assert_eq!(
            evaluate_voice_session("Discord.exe", TransportLink::BluetoothLeAudio, false, true),
            None
        );
        assert_eq!(
            evaluate_voice_session("Discord.exe", TransportLink::Bluetooth, true, false),
            Some(VoiceShieldAction::WarnNoSecondaryMic)
        );
    }
}
