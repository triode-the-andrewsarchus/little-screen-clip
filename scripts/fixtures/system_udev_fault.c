/* Private acceptance-only interposition; never manufacture kernel events. */
#define _GNU_SOURCE
#include <dlfcn.h>
#include <errno.h>
#include <fcntl.h>
#include <sys/eventfd.h>
#include <stdatomic.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <time.h>
#include <unistd.h>

static atomic_uint attempts;
static atomic_uint reconnect_after;
static int readable_fd = -1;
static atomic_int overflow_stage;
static _Atomic uint64_t enabled_ms;

static uint64_t milliseconds(void) {
    struct timespec now;
    clock_gettime(CLOCK_MONOTONIC, &now);
    return (uint64_t)now.tv_sec * 1000 + now.tv_nsec / 1000000;
}

__attribute__((constructor)) static void owner(void) {
    if (!getenv("VEYLAR_UDEV_FAULT_OWNER")) {
        char pid[32];
        snprintf(pid, sizeof pid, "%ld", (long)getpid());
        setenv("VEYLAR_UDEV_FAULT_OWNER", pid, 1);
    }
}

static int owned(void) {
    const char *pid = getenv("VEYLAR_UDEV_FAULT_OWNER");
    return pid && strtol(pid, NULL, 10) == (long)getpid();
}

/* Keep each fault visible until the driver has observed its effect. The
 * original minimum retry counts and interval checks still apply under load. */
static int observed(const char *gate) {
    const char *path = getenv(gate);
    return !path || access(path, F_OK) == 0;
}

static void record(const char *event, int attempt) {
    const char *path = getenv("VEYLAR_UDEV_FAULT_LOG");
    if (!path) return;
    int fd = open(path, O_WRONLY | O_CREAT | O_APPEND | O_CLOEXEC, 0600);
    if (fd < 0) return;
    dprintf(fd, "%llu %ld %s %d\n", (unsigned long long)milliseconds(), (long)getpid(), event, attempt);
    close(fd);
}

int udev_monitor_enable_receiving(void *monitor) {
    int (*next)(void *) = dlsym(RTLD_NEXT, "udev_monitor_enable_receiving");
    if (!owned()) return next(monitor);
    unsigned attempt = atomic_fetch_add(&attempts, 1);
    int recovering = atomic_load(&overflow_stage) == 2;
    if (attempt < 4 || !observed("VEYLAR_UDEV_SAW_DENIAL") ||
        (recovering && (attempt < atomic_load(&reconnect_after) ||
                        !observed("VEYLAR_UDEV_SAW_GAP")))) {
        record("denied", attempt);
        errno = EACCES;
        return -EACCES;
    }
    int result = next(monitor);
    record(result < 0 ? "real-error" : "enabled", attempt);
    if (result >= 0 && !atomic_load(&enabled_ms)) atomic_store(&enabled_ms, milliseconds());
    return result;
}

int udev_monitor_get_fd(void *monitor) {
    int (*next)(void *) = dlsym(RTLD_NEXT, "udev_monitor_get_fd");
    // The monitor polls via rustix, which can bypass libc poll(). Provide
    // one readable private descriptor for the synthetic receive failure.
    // The real monitor stays untouched. This FD lives until the test exits.
    uint64_t enabled = atomic_load(&enabled_ms);
    int expected = 0;
    if (owned() && enabled && milliseconds() - enabled >= 4000 &&
        observed("VEYLAR_UDEV_SAW_SUBSCRIPTION") &&
        atomic_compare_exchange_strong(&overflow_stage, &expected, 1)) {
        readable_fd = eventfd(1, EFD_CLOEXEC | EFD_NONBLOCK);
        if (readable_fd >= 0) return readable_fd;
        atomic_store(&overflow_stage, 0);
    }
    return next(monitor);
}

void *udev_monitor_receive_device(void *monitor) {
    void *(*next)(void *) = dlsym(RTLD_NEXT, "udev_monitor_receive_device");
    int expected = 1;
    if (owned() && atomic_compare_exchange_strong(&overflow_stage, &expected, 2)) {
        atomic_store(&reconnect_after, atomic_load(&attempts) + 2);
        record("overflow", -1);
        errno = ENOBUFS;
        return NULL;
    }
    return next(monitor);
}
