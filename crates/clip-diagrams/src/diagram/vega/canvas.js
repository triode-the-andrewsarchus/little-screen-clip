// Vega's text metrics and word-cloud collision masks need a canvas, even with
// the SVG renderer. This object has only the text methods used by those paths.
globalThis.document = Object.freeze({
    createElement(name) {
        if (name !== 'canvas') return null;
        const runs = [];
        const stack = [];
        let x = 0, y = 0, angle = 0;
        const draw = (ctx, text, dx, dy, stroke) => {
            if (runs.length >= 4096) throw Error('Vega word-cloud glyph budget exceeded');
            runs.push({text: String(text), font: String(ctx.font),
                x: x + dx, y: y + dy, angle, centered: ctx.textAlign === 'center', stroke});
        };
        const context = {
            font: '11px Arimo',
            textAlign: 'start',
            lineWidth: 1,
            measureText(text) {
                return {width: __clipVegaMeasure(this.font, String(text))};
            },
            save() { stack.push([x, y, angle, this.font, this.textAlign, this.lineWidth]); },
            restore() {
                if (stack.length) [x, y, angle, this.font, this.textAlign, this.lineWidth] = stack.pop();
            },
            translate(dx, dy) { x += dx; y += dy; },
            rotate(radians) { angle += radians * 180 / Math.PI; },
            clearRect() { runs.length = 0; },
            fillText(text, dx, dy) { draw(this, text, dx, dy, 0); },
            strokeText(text, dx, dy) { draw(this, text, dx, dy, this.lineWidth); },
            getImageData(left, top, width, height) {
                if (left !== 0 || top !== 0) throw Error('Vega glyph masks require a full canvas');
                const data = width === 1 && height === 1 && !runs.length ? new Uint8Array(4) :
                    __clipVegaSprite(JSON.stringify({width, height, runs}));
                return {data, width, height};
            }
        };
        return {width: 0, height: 0, getContext(type) { return type === '2d' ? context : null; }};
    }
});
