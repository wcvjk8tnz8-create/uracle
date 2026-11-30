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

/* Returns a JSON string with the real path + detected container format. */
char *uracle_download(const char *url, const char *dest, uint32_t threads,
                      uint8_t overwrite, UracleProgressCallback cb, void *userdata);
/* Returns JSON with a suggested filename and format, no download. */
char *uracle_inspect(const char *url);
int   uracle_progress(UracleProgressC *out);
void  uracle_request_cancel(void);
void  uracle_free_string(char *s);
const char *uracle_version(void);

#ifdef __cplusplus
}
#endif
#endif

/* Extended entry points: options_json carries extra headers / Cookie / po token.
 * Example: {"cookie":"SID=...","po_token":"..."} */
char *uracle_download_ex(const char *url, const char *dest, uint32_t threads,
                         uint8_t overwrite, const char *options_json,
                         UracleProgressCallback callback, void *userdata);
char *uracle_inspect_ex(const char *url, const char *options_json);
