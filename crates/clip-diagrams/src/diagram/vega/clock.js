// D3 and Vega can enqueue callbacks, but only the preview bridge can advance
// this private clock. Nothing is scheduled on the system or on a host loop.
const clipVegaClock = (() => {
    const tasks = new Map();
    let time = 1, nextId = 0, calls = 0;
    const schedule = (callback, delay, recurring) => {
        if (typeof callback !== 'function') throw TypeError('Expected a Vega timer callback');
        if (tasks.size >= 128) throw Error('Vega timer queue exceeds the preview budget');
        const wait = Math.max(1, Number(delay) || 1);
        const id = ++nextId;
        tasks.set(id, {callback, at: time + wait, interval: recurring ? wait : 0});
        return id;
    };
    globalThis.performance = Object.freeze({now: () => time});
    globalThis.setTimeout = (callback, delay) => schedule(callback, delay, false);
    globalThis.setInterval = (callback, delay) => schedule(callback, delay, true);
    globalThis.clearTimeout = globalThis.clearInterval = id => { tasks.delete(id); };
    return {
        // Replaying from the same origin keeps Vega's now() expressions,
        // signal timestamps and the timer queue on the same timeline.
        start(epoch = Date.now()) {
            Date.now = () => epoch + time - 1;
            return epoch;
        },
        step(milliseconds = 17) {
            time += milliseconds;
            // Callbacks queued during this round run on a later round.
            const due = [...tasks].filter(([, task]) => task.at <= time)
                .sort((a, b) => a[1].at - b[1].at);
            for (const [id, task] of due) {
                if (!tasks.has(id)) continue;
                if (++calls > 512) throw Error('Vega timer work exceeds the preview budget');
                if (task.interval) task.at = time + task.interval;
                else tasks.delete(id);
                task.callback();
            }
        },
        clear() { tasks.clear(); }
    };
})();
