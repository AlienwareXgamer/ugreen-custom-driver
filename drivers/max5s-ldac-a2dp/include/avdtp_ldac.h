#pragma once
#include <stdint.h>
#include <stdbool.h>
#include <string.h>

#ifdef __cplusplus
extern "C" {
#endif

// Bluetooth L2CAP PSM for AVDTP signaling and media transport
#define MAX5S_AVDTP_PSM             0x0019u
#define MAX5S_L2CAP_MTU_3DH5        1008u
#define MAX5S_L2CAP_MTU_2DH5        672u

// AVDTP 1.3 Sony LDAC Vendor-Specific Codec Identifiers (Little-Endian on wire)
#define MAX5S_AVDTP_MEDIA_AUDIO     0x00u
#define MAX5S_AVDTP_CODEC_VENDOR    0xFFu
#define MAX5S_SONY_VENDOR_ID_LE     0x0000012Du  // Wire bytes: 2D 01 00 00
#define MAX5S_LDAC_CODEC_ID_LE      0x00AAu      // Wire bytes: AA 00

// Sample Rate Bitmask (Byte 6 of Sony LDAC Media Codec Capabilities)
#define LDAC_SR_96000               0x01u
#define LDAC_SR_88200               0x02u
#define LDAC_SR_48000               0x10u
#define LDAC_SR_44100               0x20u

// Channel Mode Bitmask (Byte 7 of Sony LDAC Media Codec Capabilities)
#define LDAC_CH_STEREO              0x01u
#define LDAC_CH_DUAL                0x02u
#define LDAC_CH_MONO                0x04u

typedef struct _MAX5S_LDAC_AVDTP_CAP {
    uint8_t media_type;      // 0x00 (Audio)
    uint8_t codec_type;      // 0xFF (Vendor-Specific)
    uint8_t vendor_id[4];    // 2D 01 00 00 (Sony 0x0000012D LE)
    uint8_t codec_id[2];     // AA 00       (LDAC 0x00AA LE)
    uint8_t sample_rates;    // 0x01 | 0x02 | 0x10 | 0x20
    uint8_t channel_modes;   // 0x01 (Stereo)
} MAX5S_LDAC_AVDTP_CAP;

static inline bool max5s_is_ldac_sep(const uint8_t* cap_bytes, size_t len) {
    if (!cap_bytes || len < sizeof(MAX5S_LDAC_AVDTP_CAP)) {
        return false;
    }
    return cap_bytes[0] == MAX5S_AVDTP_MEDIA_AUDIO &&
           cap_bytes[1] == MAX5S_AVDTP_CODEC_VENDOR &&
           cap_bytes[2] == 0x2Du && cap_bytes[3] == 0x01u &&
           cap_bytes[4] == 0x00u && cap_bytes[5] == 0x00u &&
           cap_bytes[6] == 0xAAu && cap_bytes[7] == 0x00u;
}

static inline void max5s_build_ldac_cap(
    MAX5S_LDAC_AVDTP_CAP* out_cap,
    uint8_t sample_rate_mask,
    uint8_t channel_mask
) {
    if (!out_cap) {
        return;
    }
    out_cap->media_type = MAX5S_AVDTP_MEDIA_AUDIO;
    out_cap->codec_type = MAX5S_AVDTP_CODEC_VENDOR;
    out_cap->vendor_id[0] = 0x2Du;
    out_cap->vendor_id[1] = 0x01u;
    out_cap->vendor_id[2] = 0x00u;
    out_cap->vendor_id[3] = 0x00u;
    out_cap->codec_id[0] = 0xAAu;
    out_cap->codec_id[1] = 0x00u;
    out_cap->sample_rates = sample_rate_mask;
    out_cap->channel_modes = channel_mask;
}

static inline uint16_t max5s_select_l2cap_mtu(bool edr_3dh5_supported) {
    return edr_3dh5_supported ? MAX5S_L2CAP_MTU_3DH5 : MAX5S_L2CAP_MTU_2DH5;
}

#ifdef __cplusplus
}
#endif
