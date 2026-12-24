// Stands in for TailRemote in TestPicture: answers one offer with TailRTC and
// sends 60 made-up H.264 frames a second. Needs no screen permission.
// Build: cc probe.c -I<tailrtc>/include -L<build> -ltailrtc -lmbedtls -lmbedx509 -lmbedcrypto
//        -framework Security -framework CoreFoundation -o probe
#include "tailrtc.h"
#include <stdatomic.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <time.h>
#include <unistd.h>

static tailrtc_t *rtc;
static atomic_int key = 1;
static void want_key(void *u) { (void)u; atomic_store(&key, 1); }
static void message(void *u, const uint8_t *d, size_t n) {
    (void)u;
    if (n >= 4 && !memcmp(d, "ping", 4)) tailrtc_send_datachannel(rtc, "pong", 4);
}

int main(void) {
    static char offer[65536], answer[16384];
    fread(offer, 1, sizeof offer - 1, stdin);
    tailrtc_config_t c = {.on_request_keyframe = want_key, .on_datachannel_message = message,
                          .min_bitrate_bps = 300000, .max_bitrate_bps = 25000000};
    rtc = tailrtc_create(&c);
    const char *ip = "192.0.2.1"; // never reachable: only the relay may work
    if (!rtc || tailrtc_handle_offer(rtc, offer, &ip, 1, answer, sizeof answer)) return 1;
    fwrite(answer, 1, strlen(answer) + 1, stdout);
    fflush(stdout);

    static const uint8_t sps[] = {0x67, 0x42, 0xe0, 0x34, 0x8d, 0x68, 0x05, 0x00, 0x5b, 0xa1};
    static const uint8_t pps[] = {0x68, 0xce, 0x3c, 0x80};
    static uint8_t frame[400000];
    memset(frame, 0x5a, sizeof frame);
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    int64_t t0 = t.tv_sec * 1000000000LL + t.tv_nsec;
    for (uint32_t n = 0;; n++) {
        clock_gettime(CLOCK_MONOTONIC, &t);
        int64_t wait = t0 + n * 16666667LL - (t.tv_sec * 1000000000LL + t.tv_nsec);
        if (wait > 0) usleep((useconds_t)(wait / 1000));
        tailrtc_stats_t s;
        tailrtc_get_stats(rtc, &s);
        if (!s.dtls_connected) continue;
        int k = atomic_exchange(&key, 0);
        size_t len = k ? 200000 : 25000; // about 12 Mbps
        uint32_t be = (uint32_t)(len - 4);
        frame[0] = be >> 24, frame[1] = be >> 16, frame[2] = be >> 8, frame[3] = be;
        frame[4] = k ? 0x65 : 0x41;
        tailrtc_video_frame_t f = {.codec = TAILRTC_CODEC_H264, .data = frame, .len = len, .is_avcc = 1,
                                   .rtp_timestamp_90khz = n * 1500, .is_keyframe = k,
                                   .sps = sps, .sps_len = sizeof sps, .pps = pps, .pps_len = sizeof pps};
        tailrtc_send_video_frame_ex(rtc, &f);
    }
}
