#ifndef URACLE_H
#define URACLE_H
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef struct {
    uint64_t downloaded;
    uint64_t total;      /* 0 = unknown */
    uint64_t speed_bps;
    uint8_t  stage;      /* 0 probing, 1 downloading, 2 merging, 3 done */
} UracleProgressC;

typedef void (*UracleProgressCallback)(UracleProgressC progress, void *userdata);

/* Returns a JSON string. Caller must release it with uracle_free_string. */
char *uracle_download(const char *url, const char *dest, uint32_t threads,
                      uint8_t overwrite, UracleProgressCallback cb, void *userdata);
void  uracle_request_cancel(void);
void  uracle_free_string(char *s);
const char *uracle_version(void);

#ifdef __cplusplus
}
#endif
#endif
