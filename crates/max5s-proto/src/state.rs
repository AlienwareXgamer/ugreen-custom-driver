use serde::{Deserialize, Serialize};

pub const ONBOARD_EQ_BANDS_HZ: [u32; 8] = [65, 250, 500, 1000, 2000, 4000, 8000, 16000];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AncMode {
    Off,
    Transparency,
    Adaptive,
    Manual(u8),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum VoicePromptMode {
    English,
    Chinese,
    Beep,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TransportLink {
    Bluetooth,
    BluetoothLeAudio,
    UsbC,
    Disconnected,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum EndpointTransportClass {
    ClassicA2dp,
    LeAudioLc3,
    UsbC,
    HdAudio,
    Unknown,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct OnboardEq {
    /// Gains in dB for [65, 250, 500, 1k, 2k, 4k, 8k, 16k] Hz.
    pub bands_db: [i8; 8],
    pub preset_index: u8,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HeadphoneState {
    pub link: TransportLink,
    pub battery_percent: Option<u8>,
    pub ldac_enabled: bool,
    pub multipoint_enabled: bool,
    pub game_mode_enabled: bool,
    pub spatial_audio_enabled: bool,
    pub anc_mode: AncMode,
    pub voice_prompt: VoicePromptMode,
    pub onboard_eq: OnboardEq,
}

impl Default for HeadphoneState {
    fn default() -> Self {
        Self {
            link: TransportLink::Disconnected,
            battery_percent: None,
            ldac_enabled: false,
            multipoint_enabled: false,
            game_mode_enabled: false,
            spatial_audio_enabled: false,
            anc_mode: AncMode::Off,
            voice_prompt: VoicePromptMode::English,
            onboard_eq: OnboardEq::default(),
        }
    }
}
