// PipeWire owns the data thread. The control thread alone drives the registry
// and loop. All proxies and links live exactly as long as this core connection.
#include <errno.h>
#include <pipewire/pipewire.h>
#include <pthread.h>
#include <spa/utils/result.h>
#include <spa/utils/ringbuffer.h>
#include <spa/param/audio/format-utils.h>
#include <stdatomic.h>

enum { FRAME_BYTES = 2 * sizeof(float), PLAY_FRAMES = 16384 };
struct playback {
    struct pw_stream *stream;
    struct spa_hook hook;
    struct spa_ringbuffer ring;
    uint8_t pcm[PLAY_FRAMES * FRAME_BYTES];
    _Atomic uint32_t period, gaps;
    bool primed;
};

enum { CHANNELS = 6, MAX_PORTS = 4096 };
struct port_info {
    uint32_t id, node;
    bool output;
    char *name, *alias;
};
struct graph {
    struct pw_main_loop *loop;
    struct pw_context *context;
    struct pw_core *core;
    struct pw_registry *registry;
    struct pw_filter *filter;
    struct playback *play;
    struct spa_hook registry_hook, filter_hook, core_hook;
    struct port_info ports[MAX_PORTS];
    size_t count;
    void *port[CHANNELS], *state;
    struct pw_proxy *links[CHANNELS];
    int done, error;
    uint32_t remote[CHANNELS];
};
extern void clip_process(void *, float **, uint32_t, uint32_t);
static const char *names[CHANNELS] = {"left", "right", "dry", "monitor_l", "monitor_r", "send"};

static void process(void *data, struct spa_io_position *position) {
    if (!position) return;
    struct graph *g = data;
    uint32_t n = position->clock.duration;
    float *buffers[CHANNELS] = {0};
    for (int i = 0; i < CHANNELS; i++)
        if (g->port[i])
            buffers[i] = pw_filter_get_dsp_buffer(g->port[i], n);
    clip_process(g->state, buffers, n, position->clock.rate.denom);
}
static const struct pw_filter_events filter_events = {PW_VERSION_FILTER_EVENTS, .process = process};
static void add_port(void *data, uint32_t id, uint32_t permissions, const char *type,
                     uint32_t version, const struct spa_dict *props) {
    (void)permissions;
    (void)version;
    struct graph *g = data;
    if (!props || strcmp(type, PW_TYPE_INTERFACE_Port) || g->count == MAX_PORTS)
        return;
    const char *dsp = spa_dict_lookup(props, PW_KEY_FORMAT_DSP);
    const char *name = spa_dict_lookup(props, PW_KEY_PORT_NAME);
    const char *node = spa_dict_lookup(props, PW_KEY_NODE_ID);
    const char *dir = spa_dict_lookup(props, PW_KEY_PORT_DIRECTION);
    const char *alias = spa_dict_lookup(props, PW_KEY_PORT_ALIAS);
    if (!name || !node || !dir || !dsp || !strstr(dsp, "audio"))
        return;
    struct port_info p = {id, (uint32_t)strtoul(node, NULL, 10), !strcmp(dir, "out"), strdup(name),
                          strdup(alias ? alias : name)};
    if (!p.name || !p.alias) {
        free(p.name);
        free(p.alias);
        g->error = -ENOMEM;
        return;
    }
    g->ports[g->count++] = p;
}
static void remove_port(void *data, uint32_t id) {
    struct graph *g = data;
    for (int i = 0; i < CHANNELS; i++) {
        if (g->links[i] && id == g->remote[i])
            g->error = -ENODEV;
    }
    for (size_t i = 0; i < g->count; i++) {
        if (g->ports[i].id != id)
            continue;
        free(g->ports[i].name);
        free(g->ports[i].alias);
        g->ports[i] = g->ports[--g->count];
        return;
    }
}
static const struct pw_registry_events registry_events = {
    PW_VERSION_REGISTRY_EVENTS, .global = add_port, .global_remove = remove_port};
static void done(void *data, uint32_t id, int seq) {
    if (id == PW_ID_CORE)
        ((struct graph *)data)->done = seq;
}
static void failed(void *data, uint32_t id, int seq, int res, const char *message) {
    (void)id;
    (void)seq;
    (void)message;
    ((struct graph *)data)->error = res;
}
static const struct pw_core_events core_events = {PW_VERSION_CORE_EVENTS, .done = done,
                                                  .error = failed};

int clip_iterate(struct graph *g, int ms) {
    if (g->error)
        return g->error;
    int res = pw_loop_iterate(pw_main_loop_get_loop(g->loop), ms);
    if (res < 0 && res != -EINTR)
        return res;
    if (g->filter && pw_filter_get_state(g->filter, NULL) == PW_FILTER_STATE_ERROR)
        return -EIO;
    return g->error;
}
static int roundtrip(struct graph *g) {
    int seq = pw_core_sync(g->core, PW_ID_CORE, 0);
    if (seq < 0)
        return seq;
    for (int i = 0; i < 200 && g->done != seq; i++) {
        int err = clip_iterate(g, 10);
        if (err < 0)
            return err;
    }
    return g->done == seq ? 0 : -ETIMEDOUT;
}
void clip_release(struct graph *g) {
    if (g->play && g->play->stream)
        pw_stream_destroy(g->play->stream);
    if (g->filter)
        pw_filter_destroy(g->filter);
    for (int i = 0; i < CHANNELS; i++) {
        if (g->links[i])
            pw_proxy_destroy(g->links[i]);
        g->links[i] = NULL;
    }
    if (g->registry)
        pw_proxy_destroy((struct pw_proxy *)g->registry);
    if (g->core)
        pw_core_disconnect(g->core);
    if (g->context)
        pw_context_destroy(g->context);
    if (g->loop)
        pw_main_loop_destroy(g->loop);
    while (g->count)
        remove_port(g, g->ports[g->count - 1].id);
    // The context and its data loop are gone before we release callback state.
    free(g->play);
    free(g);
}
static void initialize(void) { pw_init(NULL, NULL); }
static struct graph *connect_core(void) {
    static pthread_once_t once = PTHREAD_ONCE_INIT;
    pthread_once(&once, initialize);
    struct graph *g = calloc(1, sizeof(*g));
    if (!g)
        return NULL;
    if (!(g->loop = pw_main_loop_new(NULL)))
        goto error;
    if (!(g->context = pw_context_new(pw_main_loop_get_loop(g->loop), NULL, 0)))
        goto error;
    if (!(g->core = pw_context_connect(g->context, NULL, 0)))
        goto error;
    pw_core_add_listener(g->core, &g->core_hook, &core_events, g);
    return g;
error:
    clip_release(g);
    return NULL;
}

struct graph *clip_graph(void) {
    struct graph *g = connect_core();
    if (!g)
        return NULL;
    if (!(g->registry = pw_core_get_registry(g->core, PW_VERSION_REGISTRY, 0)))
        goto error;
    pw_registry_add_listener(g->registry, &g->registry_hook, &registry_events, g);
    if (roundtrip(g) < 0)
        goto error;
    return g;
error:
    clip_release(g);
    return NULL;
}

const char *clip_port(struct graph *g, size_t i, bool *output) {
    if (i >= g->count)
        return NULL;
    *output = g->ports[i].output;
    return g->ports[i].alias;
}
static int link_one(struct graph *g, int i, const char *target) {
    uint32_t local = SPA_ID_INVALID, remote = SPA_ID_INVALID;
    for (size_t k = 0; k < g->count; k++) {
        struct port_info *p = &g->ports[k];
        if (p->node == pw_filter_get_node_id(g->filter)) {
            if (!strcmp(p->name, names[i]))
                local = p->id;
        } else if (p->output == (i < 3) && !strcmp(p->alias, target)) {
            if (remote != SPA_ID_INVALID)
                return -EEXIST;
            remote = p->id;
        }
    }
    if (local == SPA_ID_INVALID || remote == SPA_ID_INVALID)
        return -ENOENT;
    struct pw_properties *props = pw_properties_new(NULL, NULL);
    if (!props)
        return -ENOMEM;
    pw_properties_setf(props, PW_KEY_LINK_OUTPUT_PORT, "%u", i < 3 ? remote : local);
    pw_properties_setf(props, PW_KEY_LINK_INPUT_PORT, "%u", i < 3 ? local : remote);
    g->remote[i] = remote;
    g->links[i] = pw_core_create_object(g->core, "link-factory", PW_TYPE_INTERFACE_Link,
                                        PW_VERSION_LINK, &props->dict, 0);
    pw_properties_free(props);
    return g->links[i] ? 0 : -EIO;
}
int clip_start(struct graph *g, void *state, const char **targets, unsigned rate, int *bad) {
    g->state = state;
    struct pw_properties *props =
        pw_properties_new(PW_KEY_NODE_NAME, "little-clip-live", PW_KEY_MEDIA_TYPE, "Audio",
                          PW_KEY_MEDIA_CATEGORY, "Filter", PW_KEY_NODE_AUTOCONNECT, "false", NULL);
    if (!props)
        return -ENOMEM;
    pw_properties_setf(props, PW_KEY_NODE_RATE, "1/%u", rate);
    g->filter = pw_filter_new(g->core, "Little Clip Live", props);
    if (!g->filter)
        return -EIO;
    pw_filter_add_listener(g->filter, &g->filter_hook, &filter_events, g);
    for (int i = 0; i < CHANNELS; i++) {
        if (!*targets[i])
            continue;
        g->port[i] =
            pw_filter_add_port(g->filter, i < 3 ? PW_DIRECTION_INPUT : PW_DIRECTION_OUTPUT,
                               PW_FILTER_PORT_FLAG_MAP_BUFFERS, 1,
                               pw_properties_new(PW_KEY_FORMAT_DSP, "32 bit float mono audio",
                                                 PW_KEY_PORT_NAME, names[i], NULL),
                               NULL, 0);
        if (!g->port[i])
            return -EIO;
    }
    int res =
        pw_filter_connect(g->filter, PW_FILTER_FLAG_INACTIVE | PW_FILTER_FLAG_RT_PROCESS, NULL, 0);
    if (res < 0 || (res = roundtrip(g)) < 0 || (res = roundtrip(g)) < 0)
        return res;
    for (int i = 0; i < CHANNELS; i++) {
        if (!g->port[i])
            continue;
        *bad = i;
        if ((res = link_one(g, i, targets[i])) < 0)
            return res;
    }
    *bad = -1;
    // Keep every output silent until all requested links have been installed.
    if ((res = roundtrip(g)) < 0)
        return res;
    return pw_filter_set_active(g->filter, true);
}

// One producer (the kit worker), one PipeWire data thread. SPA publishes
// completed copies with release/acquire index updates in both directions.
// A power-of-two byte capacity keeps offsets correct across uint32_t wrap.
static uint32_t prime_frames(uint32_t period) {
    return SPA_MAX(384u, period * 2);
}
static void play_process(void *data) {
    struct playback *p = data;
    struct pw_buffer *b = pw_stream_dequeue_buffer(p->stream);
    if (!b)
        return;
    struct spa_data *d = b->buffer->n_datas ? b->buffer->datas : NULL;
    if (!d || !d->data || !d->chunk) {
        pw_stream_queue_buffer(p->stream, b);
        return;
    }
    uint32_t n = SPA_MIN(b->requested ? b->requested : 128, d->maxsize / FRAME_BYTES);
    atomic_store_explicit(&p->period, n, memory_order_relaxed);
    uint32_t pos;
    uint32_t available = spa_ringbuffer_get_read_index(&p->ring, &pos) / FRAME_BYTES;
    if (available >= prime_frames(n))
        p->primed = true;
    uint32_t bytes = p->primed ? SPA_MIN(available, n) * FRAME_BYTES : 0;
    if (bytes) {
        spa_ringbuffer_read_data(&p->ring, p->pcm, sizeof(p->pcm), pos % sizeof(p->pcm),
                                 d->data, bytes);
        spa_ringbuffer_read_update(&p->ring, pos + bytes);
    }
    if (bytes < n * FRAME_BYTES) {
        memset((uint8_t *)d->data + bytes, 0, n * FRAME_BYTES - bytes);
        if (p->primed)
            atomic_fetch_add_explicit(&p->gaps, 1, memory_order_relaxed);
        p->primed = false;
    }
    d->chunk->offset = 0;
    d->chunk->stride = FRAME_BYTES;
    d->chunk->size = n * FRAME_BYTES;
    b->size = n;
    pw_stream_queue_buffer(p->stream, b);
}
static const struct pw_stream_events play_events = {
    PW_VERSION_STREAM_EVENTS, .process = play_process};

struct graph *clip_playback(void) {
    struct graph *g = connect_core();
    if (!g)
        return NULL;
    struct playback *p = g->play = calloc(1, sizeof(*p));
    if (!p)
        goto error;
    atomic_init(&p->period, 0);
    atomic_init(&p->gaps, 0);
    spa_ringbuffer_init(&p->ring);
    struct pw_properties *props = pw_properties_new(
        PW_KEY_MEDIA_TYPE, "Audio", PW_KEY_MEDIA_CATEGORY, "Playback",
        PW_KEY_MEDIA_ROLE, "Music", PW_KEY_NODE_NAME, "little-clip-drums",
        PW_KEY_NODE_LATENCY, "128/48000", NULL);
    if (!props || !(p->stream = pw_stream_new(g->core, "Drum kit", props)))
        goto error;
    pw_stream_add_listener(p->stream, &p->hook, &play_events, p);
    uint8_t storage[1024];
    struct spa_pod_builder builder = SPA_POD_BUILDER_INIT(storage, sizeof(storage));
    const struct spa_audio_info_raw info = {
        .format = SPA_AUDIO_FORMAT_F32, .channels = 2, .rate = 48000,
        .position = {SPA_AUDIO_CHANNEL_FL, SPA_AUDIO_CHANNEL_FR}};
    const struct spa_pod *format = spa_format_audio_raw_build(&builder, SPA_PARAM_EnumFormat, &info);
    if (!format || pw_stream_connect(p->stream, PW_DIRECTION_OUTPUT, PW_ID_ANY,
        PW_STREAM_FLAG_AUTOCONNECT | PW_STREAM_FLAG_MAP_BUFFERS | PW_STREAM_FLAG_RT_PROCESS,
        &format, 1) < 0)
        goto error;
    return g;
error:
    clip_release(g);
    return NULL;
}

// A zero reserve means policy has not routed us to a working sink yet.
int clip_play_status(struct graph *g, uint32_t *queued, uint32_t *gaps) {
    struct playback *p = g->play;
    if (clip_iterate(g, 0) < 0 || pw_stream_get_state(p->stream, NULL) == PW_STREAM_STATE_ERROR)
        return -EIO;
    uint32_t pos;
    *queued = spa_ringbuffer_get_write_index(&p->ring, &pos) / FRAME_BYTES;
    *gaps = atomic_load_explicit(&p->gaps, memory_order_relaxed);
    uint32_t period = atomic_load_explicit(&p->period, memory_order_relaxed);
    if (period > PLAY_FRAMES / 4)
        return -EOVERFLOW;
    return period ? (int)prime_frames(period) : 0;
}

bool clip_play_write(struct graph *g, const void *frames, size_t count) {
    struct playback *p = g->play;
    uint32_t pos;
    uint32_t queued = spa_ringbuffer_get_write_index(&p->ring, &pos) / FRAME_BYTES;
    if (queued > PLAY_FRAMES || count > PLAY_FRAMES - queued || !count)
        return false;
    uint32_t bytes = count * FRAME_BYTES;
    spa_ringbuffer_write_data(&p->ring, p->pcm, sizeof(p->pcm), pos % sizeof(p->pcm),
                              frames, bytes);
    spa_ringbuffer_write_update(&p->ring, pos + bytes);
    return true;
}
