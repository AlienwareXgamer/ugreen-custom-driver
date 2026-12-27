#include <stdint.h>
#include <stdlib.h>
#include <string.h>

#ifdef MAX5S_USE_UPSTREAM_LIBLDAC
#include "ldacBT.h"
#include "ldacBT_abr.h"
#endif

typedef struct Max5sLdacEnc {
    int32_t sample_rate_hz;
    int32_t eqmid;
    uint32_t frame_seq;
#ifdef MAX5S_USE_UPSTREAM_LIBLDAC
    HANDLE_LDAC_BT h_bt;
    HANDLE_LDAC_ABR h_abr;
#endif
} Max5sLdacEnc;

static int32_t max5s_frame_bytes_for_eqmid(int32_t eqmid) {
    // LDACBT_EQMID_HQ = 0 (990 kbps -> 330 B/frame -> 3 frames + 13 B RTP = 1003 B <= 1008 B 3-DH5 MTU)
    // LDACBT_EQMID_SQ = 1 (660 kbps -> 220 B/frame -> 2 frames + 13 B RTP = 453 B <= 672 B 2-DH5 MTU)
    // LDACBT_EQMID_MQ = 2 (330 kbps -> 110 B/frame)
    if (eqmid <= 0) {
        return 330;
    }
    if (eqmid == 1) {
        return 220;
    }
    return 110;
}

void* max5s_ldac_enc_open(int32_t sample_rate_hz, int32_t eqmid) {
    Max5sLdacEnc* ctx = (Max5sLdacEnc*)calloc(1, sizeof(Max5sLdacEnc));
    if (!ctx) {
        return NULL;
    }
    ctx->sample_rate_hz = sample_rate_hz;
    ctx->eqmid = eqmid;
    ctx->frame_seq = 0;

#ifdef MAX5S_USE_UPSTREAM_LIBLDAC
    ctx->h_bt = ldacBT_get_handle();
    if (!ctx->h_bt) {
        free(ctx);
        return NULL;
    }
    int mtu = (eqmid == 0) ? 1008 : 672;
    if (ldacBT_init_handle_encode(
            ctx->h_bt,
            mtu,
            eqmid,
            LDACBT_CHANNEL_MODE_STEREO,
            LDACBT_SMPL_FMT_S16,
            sample_rate_hz) < 0) {
        ldacBT_free_handle(ctx->h_bt);
        free(ctx);
        return NULL;
    }
    ctx->h_abr = ldac_ABR_get_handle();
    if (ctx->h_abr) {
        ldac_ABR_Init(ctx->h_abr, 100);
    }
#endif

    return ctx;
}

void max5s_ldac_enc_close(void* ptr) {
    if (!ptr) {
        return;
    }
    Max5sLdacEnc* ctx = (Max5sLdacEnc*)ptr;
#ifdef MAX5S_USE_UPSTREAM_LIBLDAC
    if (ctx->h_abr) {
        ldac_ABR_free_handle(ctx->h_abr);
    }
    if (ctx->h_bt) {
        ldacBT_close_handle(ctx->h_bt);
        ldacBT_free_handle(ctx->h_bt);
    }
#endif
    free(ctx);
}

int32_t max5s_ldac_enc_set_eqmid(void* ptr, int32_t eqmid) {
    if (!ptr || eqmid < 0 || eqmid > 2) {
        return -1;
    }
    Max5sLdacEnc* ctx = (Max5sLdacEnc*)ptr;
    ctx->eqmid = eqmid;
#ifdef MAX5S_USE_UPSTREAM_LIBLDAC
    if (ctx->h_bt) {
        return ldacBT_set_eqmid(ctx->h_bt, eqmid);
    }
#endif
    return 0;
}

int32_t max5s_ldac_enc_encode_frame(
    void* ptr,
    const int16_t* pcm_interleaved,
    uint32_t pcm_frames,
    uint8_t* out_buf,
    uint32_t out_cap,
    uint32_t* out_written
) {
    if (!ptr || !pcm_interleaved || !out_buf || !out_written) {
        return -1;
    }
    Max5sLdacEnc* ctx = (Max5sLdacEnc*)ptr;
    uint32_t expected_samples = (ctx->sample_rate_hz >= 88200) ? 256u : 128u;
    if (pcm_frames != expected_samples) {
        return -2;
    }

#ifdef MAX5S_USE_UPSTREAM_LIBLDAC
    int pcm_used = 0;
    int stream_wrote = 0;
    int frame_num = 0;
    int rc = ldacBT_encode(
        ctx->h_bt,
        (void*)pcm_interleaved,
        &pcm_used,
        out_buf,
        &stream_wrote,
        &frame_num
    );
    if (rc < 0) {
        return rc;
    }
    *out_written = (uint32_t)stream_wrote;
    return 0;
#else
    uint32_t frame_bytes = (uint32_t)max5s_frame_bytes_for_eqmid(ctx->eqmid);
    if (out_cap < frame_bytes) {
        return -3;
    }
    memset(out_buf, 0, frame_bytes);
    // Clean-room deterministic frame tag for CI/offline FFI harness when LIBLDAC_SRC_DIR is unset.
    out_buf[0] = 0xAA;
    out_buf[1] = (uint8_t)(ctx->eqmid & 0xFF);
    out_buf[2] = (uint8_t)(ctx->frame_seq & 0xFF);
    out_buf[3] = (uint8_t)((pcm_interleaved[0] >> 8) & 0xFF);
    ctx->frame_seq++;
    *out_written = frame_bytes;
    return 0;
#endif
}
