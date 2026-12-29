function clipVegaCalendarDays(data) {
    const parse = data.format?.parse;
    if (!parse || typeof parse !== 'object' || !Array.isArray(data.values) || !data.values.length) return;
    // Date.parse treats ISO date-only strings as UTC midnight. For an authored
    // local timeunit that can move a measurement into the preceding bucket.
    for (const transform of Array.isArray(data.transform) ? data.transform : []) {
        const field = transform?.field;
        if (transform?.type === 'timeunit' && (transform.timezone ?? 'local') === 'local'
            && typeof field === 'string' && Object.hasOwn(parse, field) && parse[field] === 'date'
            && data.values.every(row => typeof row?.[field] === 'string' && /^\d{4}-\d\d-\d\d$/.test(row[field]))) {
            parse[field] = 'date:%Y-%m-%d';
        }
    }
}

// GeoShape traces the projection for both scene bounds and SVG export.
// For a single projected shape in compiled Vega-Lite, GeoPath can keep
// the identical path data on the item and avoid the second projection.
// Leave custom shapes, field assignments and transform chains alone.
function clipVegaProject(mark) {
    if (mark.type !== 'shape' || mark.transform?.length !== 1) return;
    const geo = mark.transform[0];
    if (geo?.type !== 'geoshape' || (geo.as != null && geo.as !== 'shape')) return;
    mark.type = 'path';
    mark.transform = [{...geo, type: 'geopath', field: geo.field ?? 'datum', as: 'path'}];
}

function clipVegaPrepare(scope, lite) {
    let changed = false;
    const visit = item => {
        if (!item || typeof item !== 'object') return;
        clipVegaCalendarDays(item);
        if (lite) clipVegaProject(item);
        for (const transform of Array.isArray(item.transform) ? item.transform : []) {
            if (transform?.type === 'force' && (transform.static === false || transform.static === undefined)) {
                transform.static = true;
                changed = true;
            }
        }
        for (const child of Array.isArray(item.data) ? item.data : []) visit(child);
        for (const child of Array.isArray(item.marks) ? item.marks : []) visit(child);
    };
    visit(scope);
    return changed;
}

function clipVegaTimers(runtime, requested) {
    const streams = (runtime.streams || []).filter(stream => stream.source === 'timer');
    if (!streams.length || runtime.eventConfig?.timer === false) return {kind: 'none'};
    const periods = streams.map(stream => Number(stream.type ?? 0));
    if (periods.every(ms => ms === 0)) return {kind: 'settle'};
    const interval_ms = periods[0];
    // Preserve the initial frame for mixed periods. Advancing them in just
    // one order could misrepresent the authored signal dependencies.
    if (!Number.isInteger(interval_ms) || interval_ms < 100 || interval_ms > 60000
        || !periods.every(ms => ms === interval_ms)) return {kind: 'initial'};
    if (requested && requested.interval_ms !== interval_ms) throw Error('Chart timer changed.');
    const epoch_ms = clipVegaClock.start(requested?.epoch_ms);
    return {kind: 'playback', frame: {epoch_ms, interval_ms, index: requested?.index ?? 0}};
}

async function clipVegaFrame(view, timer, warnings) {
    await view.runAsync();
    if (timer.kind === 'settle') {
        for (let index = 0; index < 48; ++index) {
            clipVegaClock.step();
            await view.runAsync();
        }
        warnings.push('Immediate chart timers ran for a bounded static frame.');
    } else if (timer.frame) {
        for (let index = 0; index < timer.frame.index; ++index) {
            clipVegaClock.step(timer.frame.interval_ms);
            await view.runAsync();
        }
        warnings.push('Preview timer advances one authored interval per step.');
    } else if (timer.kind === 'initial') {
        warnings.push('Static frame shown at the chart’s initial timer state.');
    }
}

function clipVegaCrampedFit(spec, view) {
    const type = typeof spec.autosize === 'string' ? spec.autosize : spec.autosize?.type;
    if ((type !== 'fit' && type !== 'fit-x') || !spec.title || !Number.isFinite(spec.width)
        || spec.width <= 0) return false;
    const title = view.scenegraph().root.items?.[0]?.items?.find(mark => mark.role === 'title');
    const titleWidth = title ? title.bounds.x2 - title.bounds.x1 : 0;
    return view.width() < spec.width * 0.6 || titleWidth > spec.width * 0.92;
}

// A denied resource must finish the export even if Vega is still
// polling for artwork through the suspended browser timer queue.
function clipVegaResources(samples = {}) {
    let failure;
    let resourceError = 'Vega previews accept inline data and verified example datasets only. External files, images and URLs are disabled.';
    let stopRender;
    const unavailable = new Promise(resolve => { stopRender = resolve; });
    const refuse = () => {
        failure ??= Error(resourceError);
        stopRender(null);
        return Promise.reject(failure);
    };
    const examples = new Map();
    const loader = {
        sanitize: refuse,
        load(key) {
            if (typeof key !== 'string') return refuse();
            if (!examples.has(key)) {
                const optional = Object.hasOwn(samples, key);
                const data = optional ? samples[key] : __clipVegaData(key);
                if (data == null) {
                    if (optional) resourceError = 'Place ' + key.split('/').pop()
                        + ' from vega-datasets 3.3.1 in the sample cache and reopen the chart.'
                        + ' You can also supply inline data.\n\nCache folder\n'
                        + '$XDG_CACHE_HOME/little-screen-clip/vega-datasets/\n'
                        + 'The default is ~/.cache/little-screen-clip/vega-datasets/.';
                    return refuse();
                }
                examples.set(key, data);
            }
            return Promise.resolve(examples.get(key));
        }
    };
    return {
        loader, unavailable, examples,
        get failure() { return failure; }
    };
}

// Collect compiler and runtime diagnostics under the same limits. Vega can
// emit a warning per datum, so keep repeated messages out of the preview.
function clipVegaLogger(warnings, errors) {
    const message = args => args.map(value => String(value)).join(' ').slice(0, 1024);
    return {
        level(value) { return arguments.length ? this : vega.Warn; },
        warn(...args) {
            const text = message(args);
            if (warnings.length < 16 && !warnings.includes(text)) warnings.push(text);
            return this;
        },
        error(...args) { if (errors.length < 16) errors.push(message(args)); return this; },
        info() { return this; }, debug() { return this; }
    };
}

globalThis.__renderVega = async input => {
    const request = JSON.parse(input);
    const warnings = [];
    const errors = [];
    const resources = clipVegaResources(request.samples);
    const {loader, unavailable, examples} = resources;
    const logger = clipVegaLogger(warnings, errors);
    const spec = request.lite ? vegaLite.compile(request.spec, {logger}).spec : request.spec;
    if (clipVegaPrepare(spec, request.lite)) warnings.push('Force layout is settled for a static preview.');
    vega.setRandom(vega.randomLCG(1));
    const createView = chart => {
        // Vega can parse inline rows in place. Retain the untouched layout
        // input in case a fit chart needs a second, padded layout pass.
        const runtime = vega.parse(structuredClone(chart));
        const timer = clipVegaTimers(runtime, request.frame);
        // Register supported streams even at frame zero. No callbacks run
        // until the bridge explicitly advances the private clock.
        const enabled = timer.kind === 'settle' || timer.kind === 'playback';
        runtime.eventConfig = {...runtime.eventConfig, selector: false, timer: enabled};
        return [new vega.View(runtime, {renderer: 'none', loader, logger}), timer];
    };
    let [view, timer] = createView(spec);
    try {
        await clipVegaFrame(view, timer, warnings);
        if (!resources.failure && !errors.length && timer.kind === 'none' && clipVegaCrampedFit(spec, view)) {
            view.finalize();
            vega.setRandom(vega.randomLCG(1));
            [view] = createView({...spec, autosize: 'pad'});
            warnings.push('Extra space preserves a readable plot beneath the chart title.');
        }
        const svg = await Promise.race([view.toSVG(), unavailable]);
        if (resources.failure) throw resources.failure;
        if (errors.length) throw Error(errors.join('\n'));
        if (examples.size) {
            const files = [...new Set([...examples.keys()].map(key => key.split('/').pop()))];
            warnings.unshift('Using offline Vega example data for ' + files.join(', ') + '. External links are disabled.');
        }
        return JSON.stringify({svg, warnings, frame: timer.frame});
    } catch (error) {
        throw resources.failure ?? error;
    } finally {
        view.finalize();
        clipVegaClock.clear();
    }
};
