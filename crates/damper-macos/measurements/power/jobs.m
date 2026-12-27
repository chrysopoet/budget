// A single process so the energy counter includes both workers.
#import <Foundation/Foundation.h>
#include <IOKit/ps/IOPowerSources.h>
#include <IOKit/ps/IOPSKeys.h>
#include <libproc.h>
#include <time.h>
#include <unistd.h>
#include <zlib.h>

enum { jobs = 12, size = 1 << 20 };

static bool matches_source(CFStringRef requested) {
    CFTypeRef info = IOPSCopyPowerSourcesInfo();
    if (!info) return false;
    CFStringRef source = IOPSGetProvidingPowerSourceType(info);
    bool matches = source && CFEqual(source, requested);
    CFRelease(info);
    return matches;
}

static uint64_t energy(void) {
    struct rusage_info_v6 r = {0};
    if (proc_pid_rusage(getpid(), RUSAGE_INFO_V6, (rusage_info_t *)&r)) {
        perror("proc_pid_rusage");
        exit(2);
    }
    return r.ri_energy_nj;
}

static bool archive(unsigned job, bool corrupt) {
    unsigned char *src = malloc(size), *out = malloc(size);
    uLongf bytes = compressBound(size), restored = size;
    unsigned char *packed = malloc(bytes);
    if (!src || !out || !packed) exit(2);
    uint32_t state = 27 + job;
    for (size_t i = 0; i < size; i++) {
        state = 1664525u * state + 1013904223u;
        src[i] = state >> 24;
    }
    bool ok = compress2(packed, &bytes, src, size, 6) == Z_OK;
    if (corrupt && ok) packed[0] ^= 1;
    ok = ok && uncompress(out, &restored, packed, bytes) == Z_OK
        && restored == size && memcmp(src, out, size) == 0;
    free(packed);
    free(out);
    free(src);
    return ok;
}

int main(int argc, char **argv) {
    @autoreleasepool {
        if (argc == 2 && !strcmp(argv[1], "control"))
            return archive(0, false) && !archive(0, true) ? 0 : 1;
        if (argc != 3) return 2;
        CFStringRef source;
        if (!strcmp(argv[2], "battery")) source = CFSTR(kIOPSBatteryPowerValue);
        else if (!strcmp(argv[2], "ac")) source = CFSTR(kIOPSACPowerValue);
        else return 2;
        if (strcmp(argv[1], "1") && strcmp(argv[1], "2")) return 2;
        size_t workers = (size_t)atoi(argv[1]);
        NSProcessInfo *host = NSProcessInfo.processInfo;
        NSProcessInfoThermalState thermal = host.thermalState;
        if (!matches_source(source) || thermal != NSProcessInfoThermalStateNominal) {
            fprintf(stderr, "expected %s power and nominal thermal state before work\n", argv[2]);
            return 3;
        }
        uint64_t *finished = calloc(jobs, sizeof(*finished));
        if (!finished) return 2;
        uint64_t initial = energy();
        uint64_t start = clock_gettime_nsec_np(CLOCK_MONOTONIC_RAW);
        dispatch_apply(workers, dispatch_get_global_queue(QOS_CLASS_DEFAULT, 0), ^(size_t lane) {
            for (size_t i = lane; i < jobs; i += workers) {
                if (archive((unsigned)i, false))
                    finished[i] = clock_gettime_nsec_np(CLOCK_MONOTONIC_RAW) - start;
            }
        });
        uint64_t elapsed = clock_gettime_nsec_np(CLOCK_MONOTONIC_RAW) - start;
        uint64_t final = energy();
        if (!matches_source(source) || thermal != host.thermalState) {
            fprintf(stderr, "supply or thermal state changed during work\n");
            free(finished);
            return 3;
        }
        if (final <= initial) {
            fprintf(stderr, "no positive process energy delta\n");
            free(finished);
            return 4;
        }
        for (size_t i = 0; i < jobs; ++i) {
            if (!finished[i] || finished[i] > elapsed) {
                fprintf(stderr, "verification or latency failed for job %zu\n", i);
                free(finished);
                return 5;
            }
        }
        double joules = (final - initial) / 1e9;
        printf("{\"elapsed\":%.6f,\"foreground\":%.6f,\"energy\":%.9f,"
               "\"efficiency\":%.6f,\"verified\":%d,\"thermal\":%ld}\n",
               elapsed / 1e6, finished[jobs - 1] / 1e6, joules,
               jobs / joules, jobs, (long)thermal);
        free(finished);
        return 0;
    }
}
