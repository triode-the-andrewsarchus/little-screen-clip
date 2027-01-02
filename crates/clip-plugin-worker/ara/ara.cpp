#include "ara.h"

#include "ARACLAP.h"
#include "clap/entry.h"
#include "clap/ext/audio-ports-config.h"
#include "clap/ext/draft/configurable-audio-ports.h"
#include "clap/ext/latency.h"
#include "clap/ext/render.h"
#include "clap/ext/thread-check.h"
#include "clap/factory/plugin-factory.h"

#include <algorithm>
#include <array>
#include <atomic>
#include <cmath>
#include <cstdio>
#include <cstring>
#include <dlfcn.h>
#include <limits>
#include <new>
#include <stdexcept>
#include <thread>

namespace {
using namespace ARA;

constexpr uint32_t block_size = 2048;
constexpr uint32_t max_archive_size = 4 * 1024 * 1024;
constexpr size_t max_archive_id = 1024;

void require(bool condition, const char *message)
{
    if (!condition)
        throw std::runtime_error(message);
}

template <typename... Pointers>
bool present(Pointers... pointers)
{
    return (... && (pointers != nullptr));
}

struct Region {
    const float *input;
    uint32_t rate, channels, frames, trim, length;
    int64_t timeline;
    double bpm;
    float *output;

    double seconds(int64_t position) const { return double(position) / rate; }

    void validate() const
    {
        require(present(input, output), "Missing ARA input or output buffer");
        require((channels == 1 || channels == 2) && rate > 0
                && frames <= std::numeric_limits<size_t>::max() / (sizeof(float) * channels),
                "Invalid ARA source format");
        require(trim < frames && length > 0 && length <= frames - trim,
                "Invalid ARA playback region range");
        require(timeline <= std::numeric_limits<int64_t>::max() - length && bpm >= 1 && bpm <= 1000,
                "Invalid ARA timeline or tempo");
    }
};

struct AudioReader {
    bool use_double;
};

template <typename Sample>
void copy_channel(const Region &region, uint32_t channel, int64_t position, int64_t count,
                  Sample *out)
{
    const auto prefix = position < 0 ? (position <= -count ? count : -position) : 0;
    const auto source = std::clamp<int64_t>(position, 0, region.frames);
    const auto available = std::min(count - prefix, region.frames - source);
    std::fill_n(out, prefix, Sample(0));
    for (int64_t i = 0; i < available; ++i)
        out[prefix + i] = Sample(region.input[(source + i) * region.channels + channel]);
    std::fill_n(out + prefix + available, count - prefix - available, Sample(0));
}

const ARAAudioAccessControllerInterface audio_access {
    sizeof(ARAAudioAccessControllerInterface),
    [](ARAAudioAccessControllerHostRef host, ARAAudioSourceHostRef source, ARABool use_double)
        noexcept -> ARAAudioReaderHostRef {
        if (reinterpret_cast<void *>(source) != host)
            return nullptr;
        return reinterpret_cast<ARAAudioReaderHostRef>(new (std::nothrow) AudioReader{use_double != 0});
    },
    [](ARAAudioAccessControllerHostRef host, ARAAudioReaderHostRef ref, ARASamplePosition position,
       ARASampleCount count, void *const buffers[]) noexcept -> ARABool {
        const auto &region = *reinterpret_cast<const Region *>(host);
        // Permit a whole-source read, plus ordinary out-of-range windows at either end.
        if (!ref || count < 0 || count > std::max<uint32_t>(region.frames, 1024 * 1024))
            return kARAFalse;
        if (count == 0)
            return kARATrue;
        const auto &reader = *reinterpret_cast<const AudioReader *>(ref);
        for (uint32_t channel = 0; channel < region.channels; ++channel) {
            if (!buffers || !buffers[channel])
                return kARAFalse;
            if (reader.use_double)
                copy_channel(region, channel, position, count, static_cast<double *>(buffers[channel]));
            else
                copy_channel(region, channel, position, count, static_cast<float *>(buffers[channel]));
        }
        return kARATrue;
    },
    [](ARAAudioAccessControllerHostRef, ARAAudioReaderHostRef ref) noexcept {
        delete reinterpret_cast<AudioReader *>(ref);
    },
};

struct Archive {
    const uint8_t *input;
    uint32_t input_size;
    uint8_t *output;
    uint32_t capacity;
    const char *id = nullptr;
    size_t prefix = 0;
    ARASize written = 0;
    bool failed = false;

    void set_id(const char *document_id)
    {
        require(document_id, "ARA factory has no archive identifier");
        prefix = strnlen(document_id, max_archive_id);
        require(prefix > 0 && prefix < max_archive_id, "Invalid ARA archive identifier");
        ++prefix; // Keep the terminator in the envelope.
        id = document_id;
        require(capacity >= prefix, "ARA output archive buffer is too small");
        if (input_size) {
            require(input_size > prefix && std::memcmp(input, id, prefix) == 0,
                    "ARA archive belongs to a different plug-in format");
            input += prefix;
            input_size -= static_cast<uint32_t>(prefix);
        }
        std::memcpy(output, id, prefix);
    }

    uint32_t size() const { return written ? static_cast<uint32_t>(prefix + written) : 0; }
};

const ARAArchivingControllerInterface archive_access {
    sizeof(ARAArchivingControllerInterface),
    [](ARAArchivingControllerHostRef host, ARAArchiveReaderHostRef reader) noexcept -> ARASize {
        const auto &archive = *reinterpret_cast<const Archive *>(host);
        return reinterpret_cast<void *>(reader) == host ? archive.input_size : 0;
    },
    [](ARAArchivingControllerHostRef host, ARAArchiveReaderHostRef reader, ARASize offset,
       ARASize length, ARAByte buffer[]) noexcept -> ARABool {
        auto &archive = *reinterpret_cast<Archive *>(host);
        if (reinterpret_cast<void *>(reader) != host || offset > archive.input_size
            || length > archive.input_size - offset || (length && !buffer)) {
            archive.failed = true;
            return kARAFalse;
        }
        if (length)
            std::memcpy(buffer, archive.input + offset, length);
        return kARATrue;
    },
    [](ARAArchivingControllerHostRef host, ARAArchiveWriterHostRef writer, ARASize offset,
       ARASize length, const ARAByte buffer[]) noexcept -> ARABool {
        auto &archive = *reinterpret_cast<Archive *>(host);
        const auto capacity = archive.capacity - archive.prefix;
        if (reinterpret_cast<void *>(writer) != host || offset > capacity
            || length > capacity - offset || (length && !buffer)) {
            archive.failed = true;
            return kARAFalse;
        }
        if (!length)
            return kARATrue;
        auto *bytes = archive.output + archive.prefix;
        if (offset > archive.written)
            std::memset(bytes + archive.written, 0, offset - archive.written);
        std::memcpy(bytes + offset, buffer, length);
        archive.written = std::max(archive.written, offset + length);
        return kARATrue;
    },
    [](ARAArchivingControllerHostRef, float) noexcept {},
    [](ARAArchivingControllerHostRef, float) noexcept {},
    [](ARAArchivingControllerHostRef host, ARAArchiveReaderHostRef reader) noexcept -> ARAPersistentID {
        const auto &archive = *reinterpret_cast<const Archive *>(host);
        return reinterpret_cast<void *>(reader) == host ? archive.id : nullptr;
    },
};

// One constant musical context. Audio-source timing/content remains plug-in owned.
struct MusicalContext {
    ARAContentTempoEntry tempo[2];
    ARAContentBarSignature meter{4, 4, 0.0};
};

const ARAContentAccessControllerInterface content_access {
    sizeof(ARAContentAccessControllerInterface),
    [](ARAContentAccessControllerHostRef, ARAMusicalContextHostRef, ARAContentType type)
        noexcept -> ARABool {
        return type == kARAContentTypeTempoEntries || type == kARAContentTypeBarSignatures;
    },
    [](ARAContentAccessControllerHostRef, ARAMusicalContextHostRef, ARAContentType)
        noexcept -> ARAContentGrade {
        return kARAContentGradeApproved;
    },
    [](ARAContentAccessControllerHostRef host, ARAMusicalContextHostRef, ARAContentType type,
       const ARAContentTimeRange *) noexcept -> ARAContentReaderHostRef {
        auto &context = *reinterpret_cast<MusicalContext *>(host);
        if (type == kARAContentTypeTempoEntries)
            return reinterpret_cast<ARAContentReaderHostRef>(&context.tempo);
        if (type == kARAContentTypeBarSignatures)
            return reinterpret_cast<ARAContentReaderHostRef>(&context.meter);
        return nullptr;
    },
    [](ARAContentAccessControllerHostRef, ARAAudioSourceHostRef, ARAContentType) noexcept -> ARABool {
        return kARAFalse;
    },
    [](ARAContentAccessControllerHostRef, ARAAudioSourceHostRef, ARAContentType)
        noexcept -> ARAContentGrade {
        return kARAContentGradeInitial;
    },
    [](ARAContentAccessControllerHostRef, ARAAudioSourceHostRef, ARAContentType,
       const ARAContentTimeRange *) noexcept -> ARAContentReaderHostRef { return nullptr; },
    [](ARAContentAccessControllerHostRef host, ARAContentReaderHostRef ref) noexcept -> ARAInt32 {
        const auto &context = *reinterpret_cast<const MusicalContext *>(host);
        return reinterpret_cast<const void *>(ref) == &context.tempo ? 2 : 1;
    },
    [](ARAContentAccessControllerHostRef host, ARAContentReaderHostRef ref, ARAInt32 index)
        noexcept -> const void * {
        const auto &context = *reinterpret_cast<const MusicalContext *>(host);
        if (reinterpret_cast<const void *>(ref) == &context.tempo)
            return index >= 0 && index < 2 ? &context.tempo[index] : nullptr;
        return reinterpret_cast<const void *>(ref) == &context.meter && index == 0
            ? &context.meter : nullptr;
    },
    [](ARAContentAccessControllerHostRef, ARAContentReaderHostRef) noexcept {},
};

thread_local bool audio_thread = false;

struct AudioThread {
    AudioThread() { audio_thread = true; }
    ~AudioThread() { audio_thread = false; }
};

struct ClapHost {
    const std::thread::id main = std::this_thread::get_id();
    std::atomic<bool> callback{false};
    std::atomic<bool> restart{false};

    static ClapHost &get(const clap_host_t *host)
    {
        return *static_cast<ClapHost *>(host->host_data);
    }

    const clap_host_t table {
        CLAP_VERSION, this, "Little Screen Clip", "Little Screen Clip", "", "1",
        [](const clap_host_t *, const char *id) noexcept -> const void * {
            static const clap_host_thread_check_t check {
                [](const clap_host_t *host) noexcept {
                    return !audio_thread && std::this_thread::get_id() == get(host).main;
                },
                [](const clap_host_t *) noexcept { return audio_thread; },
            };
            return id && std::strcmp(id, CLAP_EXT_THREAD_CHECK) == 0 ? &check : nullptr;
        },
        [](const clap_host_t *host) noexcept { get(host).restart.store(true); },
        [](const clap_host_t *) noexcept {},
        [](const clap_host_t *host) noexcept { get(host).callback.store(true); },
    };

    void pump(const clap_plugin_t *plugin)
    {
        if (callback.exchange(false) && plugin->on_main_thread)
            plugin->on_main_thread(plugin);
        require(!restart.exchange(false), "ARA plug-in requested a restart during offline rendering");
    }
};

void silent_assert(ARAAssertCategory, const void *, const char *) {}

class Session {
public:
    Session(Region &region, Archive &archive)
        : region_(region), archive_(archive), context_{{{0, 0}, {60.0 / region.bpm, 1}}} {}
    Session(const Session &) = delete;
    Session &operator=(const Session &) = delete;
    ~Session();

    void open(const char *path);
    void create_model();
    void bind_playback();
    void render();
    void save();

private:
    template<typename Interface>
    const Interface *extension(const char *id) const
    {
        return static_cast<const Interface *>(plugin_->get_extension(plugin_, id));
    }

    void close_edit()
    {
        editing_ = false;
        api_->endEditing(doc_);
    }

    uint32_t input_ports() const;
    void deactivate();
    void destroy_model();

    Region &region_;
    Archive &archive_;
    MusicalContext context_;
    ClapHost host_;
    ARADocumentControllerHostInstance host_doc_{};
    ARAAssertFunction assert_function_ = silent_assert;
    void *module_ = nullptr;
    const clap_plugin_entry_t *entry_ = nullptr;
    const ARAFactory *factory_ = nullptr;
    const clap_plugin_t *plugin_ = nullptr;
    const ARADocumentControllerInterface *api_ = nullptr;
    ARADocumentControllerRef doc_ = nullptr;
    ARAMusicalContextRef musical_context_ = nullptr;
    ARARegionSequenceRef sequence_ = nullptr;
    ARAAudioSourceRef source_ = nullptr;
    ARAAudioModificationRef modification_ = nullptr;
    ARAPlaybackRegionRef region_ref_ = nullptr;
    bool editing_ = false;
    bool active_ = false;
    bool processing_ = false;
};

void Session::deactivate()
{
    if (processing_) {
        const AudioThread thread;
        plugin_->stop_processing(plugin_);
        processing_ = false;
    }
    if (active_) {
        plugin_->deactivate(plugin_);
        active_ = false;
    }
}

Session::~Session()
{
    deactivate();
    if (plugin_ && plugin_->destroy)
        plugin_->destroy(plugin_);
    destroy_model();
    if (factory_)
        factory_->uninitializeARA();
    if (entry_)
        entry_->deinit();
    if (module_)
        dlclose(module_);
}

void Session::destroy_model()
{
    if (!doc_)
        return;
    if (editing_ || musical_context_) {
        if (!editing_)
            api_->beginEditing(doc_);
        if (region_ref_)
            api_->destroyPlaybackRegion(doc_, region_ref_);
        if (modification_)
            api_->destroyAudioModification(doc_, modification_);
        if (source_)
            api_->destroyAudioSource(doc_, source_);
        if (sequence_)
            api_->destroyRegionSequence(doc_, sequence_);
        if (musical_context_)
            api_->destroyMusicalContext(doc_, musical_context_);
        close_edit();
    }
    api_->destroyDocumentController(doc_);
}

void Session::open(const char *path)
{
    module_ = dlopen(path, RTLD_NOW | RTLD_LOCAL);
    if (!module_)
        throw std::runtime_error(dlerror());
    const auto *entry = static_cast<const clap_plugin_entry_t *>(dlsym(module_, "clap_entry"));
    require(entry && clap_version_is_compatible(entry->clap_version)
            && present(entry->init, entry->deinit, entry->get_factory), "No compatible CLAP entry point");
    require(entry->init(path), "CLAP initialization failed");
    entry_ = entry;

    auto ara = static_cast<const clap_ara_factory_t *>(entry_->get_factory(CLAP_EXT_ARA_FACTORY));
    if (!ara)
        ara = static_cast<const clap_ara_factory_t *>(entry_->get_factory(CLAP_EXT_ARA_FACTORY_COMPAT));
    require(ara && present(ara->get_factory_count, ara->get_ara_factory, ara->get_plugin_id)
            && ara->get_factory_count(ara) > 0, "CLAP module does not advertise ARA 2");
    const auto *factory = ara->get_ara_factory(ara, 0);
    const auto *id = ara->get_plugin_id(ara, 0);
    require(id && *id && factory && factory->structSize >= kARAFactoryMinSize
            && present(factory->initializeARAWithConfiguration, factory->uninitializeARA,
                       factory->createDocumentControllerWithDocument), "ARA factory is incomplete");
    const auto highest = factory->highestSupportedApiGeneration;
    const auto version = std::min<ARAAPIGeneration>(highest, kARAAPIGeneration_2_3_Final);
    require(version >= kARAAPIGeneration_2_0_Final && version >= factory->lowestSupportedApiGeneration,
            "ARA factory requires an unsupported API generation");

    archive_.set_id(factory->documentArchiveID);
    const ARAInterfaceConfiguration config{sizeof(ARAInterfaceConfiguration), version, &assert_function_};
    factory->initializeARAWithConfiguration(&config);
    factory_ = factory;

    const auto *clap = static_cast<const clap_plugin_factory_t *>(entry_->get_factory(CLAP_PLUGIN_FACTORY_ID));
    require(clap && clap->create_plugin, "CLAP plug-in factory is unavailable");
    plugin_ = clap->create_plugin(clap, &host_.table, id);
    require(plugin_ && present(plugin_->init, plugin_->destroy, plugin_->get_extension,
                               plugin_->activate, plugin_->deactivate, plugin_->start_processing,
                               plugin_->stop_processing, plugin_->process), "CLAP plug-in interface is incomplete");
    require(plugin_->init(plugin_), "CLAP plug-in initialization failed");
}

void Session::create_model()
{
    host_doc_ = {
        sizeof(ARADocumentControllerHostInstance),
        reinterpret_cast<ARAAudioAccessControllerHostRef>(&region_), &audio_access,
        reinterpret_cast<ARAArchivingControllerHostRef>(&archive_), &archive_access,
        reinterpret_cast<ARAContentAccessControllerHostRef>(&context_), &content_access,
        nullptr, nullptr, nullptr, nullptr,
    };
    const ARADocumentProperties document{sizeof(ARADocumentProperties), nullptr};
    const auto *instance = factory_->createDocumentControllerWithDocument(&host_doc_, &document);
    require(instance && instance->structSize >= kARADocumentControllerInstanceMinSize
            && present(instance->documentControllerRef, instance->documentControllerInterface),
            "ARA plug-in could not create a document");
    api_ = instance->documentControllerInterface;
    require(api_->structSize >= ARA_IMPLEMENTED_STRUCT_SIZE(ARADocumentControllerInterface,
                                                           destroyDocumentController)
            && api_->destroyDocumentController, "ARA document has no destruction interface");
    doc_ = instance->documentControllerRef;
    require(api_->structSize >= ARA_IMPLEMENTED_STRUCT_SIZE(ARADocumentControllerInterface,
                                                           storeObjectsToArchive)
            && present(api_->beginEditing, api_->endEditing, api_->createMusicalContext,
                       api_->destroyMusicalContext, api_->createRegionSequence, api_->destroyRegionSequence,
                       api_->createAudioSource, api_->enableAudioSourceSamplesAccess, api_->destroyAudioSource,
                       api_->createAudioModification, api_->destroyAudioModification, api_->createPlaybackRegion,
                       api_->destroyPlaybackRegion, api_->restoreObjectsFromArchive, api_->storeObjectsToArchive),
            "ARA document does not provide the required ARA 2 methods");

    api_->beginEditing(doc_);
    editing_ = true;
    const ARAMusicalContextProperties context{sizeof(ARAMusicalContextProperties), nullptr, 0, nullptr};
    musical_context_ = api_->createMusicalContext(doc_, reinterpret_cast<ARAMusicalContextHostRef>(&context_),
                                                &context);
    require(musical_context_, "ARA musical context was rejected");
    const ARARegionSequenceProperties sequence{sizeof(ARARegionSequenceProperties), nullptr, 0,
                                                musical_context_, nullptr};
    sequence_ = api_->createRegionSequence(doc_, reinterpret_cast<ARARegionSequenceHostRef>(&sequence_),
                                           &sequence);
    require(sequence_, "ARA region sequence was rejected");
    const ARAAudioSourceProperties source{sizeof(ARAAudioSourceProperties), nullptr, "source",
                                          region_.frames, double(region_.rate), ARAChannelCount(region_.channels),
                                          kARAFalse, kARAChannelArrangementUndefined, nullptr};
    source_ = api_->createAudioSource(doc_, reinterpret_cast<ARAAudioSourceHostRef>(&region_), &source);
    require(source_, "ARA audio source was rejected");
    const ARAAudioModificationProperties modification{sizeof(ARAAudioModificationProperties),
                                                       nullptr, "modification"};
    modification_ = api_->createAudioModification(doc_, source_,
        reinterpret_cast<ARAAudioModificationHostRef>(&modification_), &modification);
    require(modification_, "ARA audio modification was rejected");
    const auto duration = region_.seconds(region_.length);
    const ARAPlaybackRegionProperties region{sizeof(ARAPlaybackRegionProperties), 0,
        region_.seconds(region_.trim), duration, region_.seconds(region_.timeline), duration,
        musical_context_, sequence_, nullptr, nullptr};
    region_ref_ = api_->createPlaybackRegion(doc_, modification_,
        reinterpret_cast<ARAPlaybackRegionHostRef>(&region_ref_), &region);
    require(region_ref_, "ARA playback region was rejected");
    if (archive_.input_size) {
        const auto archive_ref = reinterpret_cast<ARAArchiveReaderHostRef>(&archive_);
        require(api_->restoreObjectsFromArchive(doc_, archive_ref, nullptr) && !archive_.failed,
                "ARA plug-in could not restore the archive");
    }
    api_->enableAudioSourceSamplesAccess(doc_, source_, kARATrue);
    close_edit();
}

void Session::bind_playback()
{
    auto ara = extension<clap_ara_plugin_extension_t>(CLAP_EXT_ARA_PLUGINEXTENSION);
    if (!ara)
        ara = extension<clap_ara_plugin_extension_t>(CLAP_EXT_ARA_PLUGINEXTENSION_COMPAT);
    require(ara && present(ara->bind_to_document_controller, ara->get_factory)
            && ara->get_factory(plugin_) == factory_, "CLAP instance has no matching ARA binding");
    constexpr auto roles = kARAPlaybackRendererRole | kARAEditorRendererRole | kARAEditorViewRole;
    const auto *bound = ara->bind_to_document_controller(plugin_, doc_, roles, kARAPlaybackRendererRole);
    require(bound && bound->structSize >= ARA_IMPLEMENTED_STRUCT_SIZE(ARAPlugInExtensionInstance,
                                                                     playbackRendererInterface)
            && present(bound->playbackRendererRef, bound->playbackRendererInterface),
            "ARA plug-in refused the playback renderer role");
    const auto *renderer = bound->playbackRendererInterface;
    require(renderer->structSize >= kARAPlaybackRendererInterfaceMinSize && renderer->addPlaybackRegion,
            "ARA playback renderer interface is incomplete");
    renderer->addPlaybackRegion(bound->playbackRendererRef, region_ref_);
}

bool ports_match(const clap_plugin_audio_ports_t &ports, const clap_plugin_t *plugin, uint32_t channels)
{
    const auto in_count = ports.count(plugin, true);
    clap_audio_port_info_t out{}, in{};
    return ports.count(plugin, false) == 1 && ports.get(plugin, 0, false, &out)
        && out.channel_count == channels
        && (in_count == 0 || (in_count == 1 && ports.get(plugin, 0, true, &in)
                             && in.channel_count == channels));
}

bool select_port_preset(const clap_plugin_audio_ports_config_t *config,
                        const clap_plugin_audio_ports_t &ports, const clap_plugin_t *plugin,
                        uint32_t channels)
{
    if (!config || !present(config->count, config->get, config->select))
        return false;
    const auto count = std::min(config->count(plugin), uint32_t(256));
    for (uint32_t i = 0; i < count; ++i) {
        clap_audio_ports_config_t info{};
        if (config->get(plugin, i, &info) && info.has_main_output && info.main_output_channel_count == channels
            && (!info.has_main_input || info.main_input_channel_count == channels)
            && config->select(plugin, info.id) && ports_match(ports, plugin, channels))
            return true;
    }
    return false;
}

uint32_t Session::input_ports() const
{
    const auto *ports = extension<clap_plugin_audio_ports_t>(CLAP_EXT_AUDIO_PORTS);
    require(ports && present(ports->count, ports->get), "ARA plug-in did not expose its audio ports");
    const auto *config = extension<clap_plugin_audio_ports_config_t>(CLAP_EXT_AUDIO_PORTS_CONFIG);
    if (ports_match(*ports, plugin_, region_.channels)
        || select_port_preset(config, *ports, plugin_, region_.channels))
        return ports->count(plugin_, true);

    auto configurable = extension<clap_plugin_configurable_audio_ports_t>("clap.configurable-audio-ports/1");
    if (!configurable)
        configurable = extension<clap_plugin_configurable_audio_ports_t>(CLAP_EXT_CONFIGURABLE_AUDIO_PORTS);
    const auto inputs = ports->count(plugin_, true);
    if (configurable && present(configurable->can_apply_configuration, configurable->apply_configuration)
        && ports->count(plugin_, false) == 1 && inputs <= 1) {
        const auto *type = region_.channels == 1 ? CLAP_PORT_MONO : CLAP_PORT_STEREO;
        const clap_audio_port_configuration_request_t request[] {
            {false, 0, region_.channels, type, nullptr},
            {true, 0, region_.channels, type, nullptr},
        };
        if (configurable->can_apply_configuration(plugin_, request, 1 + inputs)
            && configurable->apply_configuration(plugin_, request, 1 + inputs)
            && ports_match(*ports, plugin_, region_.channels))
            return ports->count(plugin_, true);
    }
    throw std::runtime_error("ARA plug-in does not support the requested mono or stereo layout");
}

int64_t fixed_time(long double value, int64_t factor)
{
    const auto scaled = std::round(value * factor);
    const auto limit = std::ldexp(1.0L, 63);
    require(scaled >= -limit && scaled < limit, "ARA timeline position exceeds CLAP transport range");
    return static_cast<int64_t>(scaled);
}

clap_event_transport_t transport_at(const Region &region, uint32_t offset)
{
    const auto seconds = static_cast<long double>(region.timeline + offset) / region.rate;
    const auto beats = seconds * region.bpm / 60.0L;
    clap_event_transport_t transport{};
    transport.header = {sizeof(transport), 0, CLAP_CORE_EVENT_SPACE_ID, CLAP_EVENT_TRANSPORT, 0};
    transport.flags = CLAP_TRANSPORT_IS_PLAYING | CLAP_TRANSPORT_HAS_SECONDS_TIMELINE
        | CLAP_TRANSPORT_HAS_BEATS_TIMELINE | CLAP_TRANSPORT_HAS_TEMPO | CLAP_TRANSPORT_HAS_TIME_SIGNATURE;
    transport.song_pos_seconds = fixed_time(seconds, CLAP_SECTIME_FACTOR);
    transport.song_pos_beats = fixed_time(beats, CLAP_BEATTIME_FACTOR);
    transport.tempo = region.bpm;
    transport.bar_number = static_cast<int32_t>(std::floor(beats / 4));
    transport.bar_start = fixed_time(static_cast<long double>(transport.bar_number) * 4, CLAP_BEATTIME_FACTOR);
    transport.tsig_num = 4;
    transport.tsig_denom = 4;
    return transport;
}

void Session::render()
{
    const auto inputs = input_ports();
    const auto *offline = extension<clap_plugin_render_t>(CLAP_EXT_RENDER);
    if (offline) {
        require(!offline->has_hard_realtime_requirement || !offline->has_hard_realtime_requirement(plugin_),
                "ARA plug-in requires realtime playback");
        require(offline->set && offline->set(plugin_, CLAP_RENDER_OFFLINE),
                "ARA plug-in rejected offline mode");
    }

    active_ = plugin_->activate(plugin_, region_.rate, 1, block_size);
    require(active_, "ARA plug-in failed to activate");
    const auto *latency = extension<clap_plugin_latency_t>(CLAP_EXT_LATENCY);
    require(!latency || (latency->get && latency->get(plugin_) == 0),
            "Offline ARA rendering requires a zero-latency playback renderer");
    host_.pump(plugin_);
    {
        const AudioThread thread;
        processing_ = plugin_->start_processing(plugin_);
    }
    require(processing_, "ARA plug-in could not start rendering");

    const clap_input_events_t in_events{nullptr,
        [](const clap_input_events_t *) noexcept -> uint32_t { return 0; },
        [](const clap_input_events_t *, uint32_t) noexcept -> const clap_event_header_t * { return nullptr; }};
    const clap_output_events_t out_events{nullptr,
        [](const clap_output_events_t *, const clap_event_header_t *) noexcept { return false; }};
    float silence[block_size]{};
    std::array<std::array<float, block_size>, 2> output{};
    float *in_channels[] = {silence, silence};
    float *out_channels[] = {output[0].data(), output[1].data()};
    const clap_audio_buffer_t in{in_channels, nullptr, region_.channels, 0,
                                 (uint64_t(1) << region_.channels) - 1};

    for (uint32_t offset = 0; offset < region_.length;) {
        const auto count = std::min(block_size, region_.length - offset);
        const auto transport = transport_at(region_, offset);
        for (auto &channel : output)
            std::fill_n(channel.data(), count, 0.0f);
        clap_audio_buffer_t out{out_channels, nullptr, region_.channels, 0, 0};
        const clap_process_t process{offset, count, &transport, inputs ? &in : nullptr, &out,
                                     inputs, 1, &in_events, &out_events};
        clap_process_status status;
        {
            const AudioThread thread;
            status = plugin_->process(plugin_, &process);
        }
        require(status >= CLAP_PROCESS_CONTINUE && status <= CLAP_PROCESS_SLEEP,
                "ARA plug-in rejected an audio block");
        host_.pump(plugin_);
        for (uint32_t i = 0; i < count; ++i)
            for (uint32_t channel = 0; channel < region_.channels; ++channel)
                region_.output[(size_t(offset) + i) * region_.channels + channel] = output[channel][i];
        offset += count;
    }
    deactivate();
}

void Session::save()
{
    const auto ref = reinterpret_cast<ARAArchiveWriterHostRef>(&archive_);
    require(api_->storeObjectsToArchive(doc_, ref, nullptr) && !archive_.failed,
            "ARA plug-in could not write an archive within the worker size limit");
}

void write_error(char *error, uint32_t capacity, const char *message)
{
    if (error && capacity)
        std::snprintf(error, capacity, "%s", message);
}
} // namespace

extern "C" int clip_ara_render(const char *plugin_path, const float *interleaved_input,
                               uint32_t sample_rate, uint32_t channels, uint32_t frames,
                               uint32_t trim_start, uint32_t render_frames, int64_t timeline_start_frame,
                               double bpm, float *interleaved_output, const uint8_t *archive_in,
                               uint32_t archive_in_size, uint8_t *archive_out, uint32_t *archive_out_size,
                               char *error, uint32_t error_capacity)
{
    const auto capacity = archive_out_size ? *archive_out_size : 0;
    if (archive_out_size)
        *archive_out_size = 0;
    write_error(error, error_capacity, "");
    try {
        require(plugin_path && *plugin_path, "Missing ARA plug-in path");
        require(archive_out && capacity > 0 && archive_in_size <= max_archive_size
                && (!archive_in_size || archive_in),
                "Invalid ARA archive buffer");
        Region region{interleaved_input, sample_rate, channels, frames, trim_start, render_frames,
                      timeline_start_frame, bpm, interleaved_output};
        region.validate();
        // Validate both endpoints before touching the plug-in.
        transport_at(region, 0);
        transport_at(region, render_frames);
        Archive archive{archive_in, archive_in_size, archive_out, std::min(capacity, max_archive_size)};
        {
            Session session(region, archive);
            session.open(plugin_path);
            session.create_model();
            session.bind_playback();
            session.render();
            session.save();
        }
        *archive_out_size = archive.size();
        return 0;
    } catch (const std::exception &exception) {
        write_error(error, error_capacity, exception.what());
    } catch (...) {
        write_error(error, error_capacity, "Unexpected exception in ARA renderer");
    }
    return 1;
}
