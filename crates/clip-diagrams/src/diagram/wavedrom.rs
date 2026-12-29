//! Canonical WaveJSON layout in a bounded, hostless embedded interpreter.

const ENGINE: &str = include_str!("../../../../vendor/wavedrom/wavedrom.unpkg.js");
const SKINS: &[&str] = &[
    include_str!("../../../../vendor/wavedrom/skins/narrow.js"),
    include_str!("../../../../vendor/wavedrom/skins/dark.js"),
    include_str!("../../../../vendor/wavedrom/skins/lowkey.js"),
    include_str!("../../../../vendor/wavedrom/skins/narrower.js"),
    include_str!("../../../../vendor/wavedrom/skins/narrowerer.js"),
];
const BRIDGE: &str = r#"
globalThis.__renderWave = (() => {
    const render = wavedrom.renderAny;
    const stringify = wavedrom.onml.stringify;
    const skins = Object.assign({}, wavedrom.waveSkin, WaveSkin);
    const labelWidth = (label, size) =>
        [...String(label).replace(/<[^>]*>/g, '')].reduce(
            (width, ch) => width + (ch.codePointAt(0) < 128 ? 0.66 : 1) * size, 0);
    const arrangeRegister = source => {
        if (!source.config || typeof source.config !== 'object' || Array.isArray(source.config)) {
            source.config = {};
        }
        const config = source.config;
        const fontsize = Math.max(6, Math.round(config.fontsize || 14));
        const hspace = Math.max(40, Math.round(config.hspace || 800));
        const lanes = Math.max(1, Math.round(config.lanes || 1));
        const bits = config.bits || source.reg.reduce((sum, field) => sum + field.bits, 0);
        if (!(lanes <= 256 && Number.isFinite(bits) && bits > 0)) return;
        const columns = Math.ceil(bits / lanes);
        if (!config.margin || typeof config.margin !== 'object' || Array.isArray(config.margin)) {
            config.margin = {};
        }
        const margin = config.margin;
        const left = margin.left ?? (config.label?.left === undefined ? 4 : Math.round(hspace / 10));
        const right = margin.right ?? (config.label?.right === undefined ? 4 : Math.round(hspace / 10));
        const step = (hspace - left - right - 1) / columns;
        const occupied = new Map();
        let column = 0;
        let longestVertical = 0;
        let before = 0;
        let after = 0;
        for (const field of source.reg) {
            if (!Number.isInteger(field.bits) || field.bits < 1) return;
            const end = column + field.bits;
            if (field.bits > bits || end > bits) return;
            const slots = [];
            for (let start = column; start < end;) {
                const lane = Math.floor(start / columns);
                const next = Math.min(end, (lane + 1) * columns);
                const center = (start + next) / 2 - lane * columns;
                slots.push({lane, center, width: (next - start) * step});
                start = next;
            }
            column = end;
            const fieldNameWidth = labelWidth(field.name, fontsize);
            if (typeof field.name === 'string' && field.rotate === undefined &&
                    slots.some(slot => fieldNameWidth + 4 > slot.width)) {
                field.rotate = -90;
                longestVertical = Math.max(longestVertical, fieldNameWidth + 5);
            }
            if (field.attr === undefined) continue;
            const original = Array.isArray(field.attr) ? field.attr : [field.attr];
            before = Math.max(before, original.length);
            const placed = [];
            for (const annotation of original) {
                if (annotation == null) {
                    placed.push(null);
                    continue;
                }
                const bounds = slots.map(slot => {
                    const middle = slot.center * step;
                    const width = typeof annotation === 'number'
                        ? slot.width : labelWidth(annotation, fontsize) + 4;
                    return {lane: slot.lane, start: middle - width / 2, end: middle + width / 2};
                });
                let row = placed.length;
                while (bounds.some(a => occupied.get(`${a.lane}:${row}`)?.some(
                    b => a.start < b.end && b.start < a.end))) row++;
                while (placed.length < row) placed.push(null);
                placed.push(annotation);
                for (const b of bounds) {
                    const key = `${b.lane}:${row}`;
                    if (!occupied.has(key)) occupied.set(key, []);
                    occupied.get(key).push(b);
                }
            }
            after = Math.max(after, placed.length);
            field.attr = placed;
        }
        const vspace = config.vspace || (before + 4) * fontsize;
        const top = margin.top ?? 1.5 * fontsize;
        const bottom = margin.bottom ?? (margin.top === undefined ? before * fontsize + 4 : 4);
        const extra = (after - before) * fontsize;
        const taller = Math.max(0, longestVertical - (vspace - top - bottom));
        if (extra || taller) {
            margin.bottom = bottom + extra;
            config.vspace = vspace + extra + taller;
            if (lanes > 1 && after) config.compact = false;
        }
    };
    const figure = source => {
        if (source.reg) arrangeRegister(source);
        const svg = render(0, source, skins);
        // The signal template hardcodes white paper even for the dark skin.
        // Change that background in our adapter before outlining/exporting.
        if (source.signal && source.config && source.config.skin === 'dark') {
            const body = svg.find(node => Array.isArray(node) && node[1] && node[1].id === 'waves_0');
            if (!body || !body[2] || body[2][0] !== 'rect') throw new Error('Missing signal paper');
            body[2][1].style = 'stroke:none;fill:#111';
        }
        return svg;
    };
    return data => {
        const source = JSON.parse(data);
        if (!source.registers) return JSON.stringify([stringify(figure(source))]);
        return JSON.stringify(source.registers.map(entry => {
            const svg = figure(entry.diagram);
            const heading = [entry.name, entry.offset, entry.access].filter(Boolean).join('  ·  ');
            if (heading) {
                const height = svg[1].height + 26;
                svg[1].height = height;
                svg[1].viewBox = `0 0 ${svg[1].width} ${height}`;
                const drawing = svg.splice(2);
                svg.push(['text', {x: 6, y: 18, 'font-size': 16, 'font-weight': 'bold'}, heading]);
                svg.push(['g', {transform: 'translate(0 24)'}, ...drawing]);
            }
            return stringify(svg);
        }));
    };
})();
globalThis.wavedrom = undefined;
globalThis.WaveSkin = undefined;
"#;

pub(super) fn svg(source: &str) -> Result<(String, Vec<String>), String> {
    let value = little_clip_core::diagram::wavejson::parse(source)
        .map_err(|error| error.chars().take(2048).collect::<String>())?;
    let input = serde_json::to_string(&value).map_err(|error| error.to_string())?;
    let output = super::script::Program {
        name: "WaveDrom",
        stack_bytes: 512 * 1024,
        scripts: &[ENGINE, SKINS[0], SKINS[1], SKINS[2], SKINS[3], SKINS[4]],
        bridge: BRIDGE,
        entry: "__renderWave",
    }
    .call(&input)?;
    let diagrams: Vec<String> = serde_json::from_str(&output).map_err(|e| e.to_string())?;
    // Outline generated SVG, isolating references and discarding executable or
    // unsupported SVG content before it can become an exportable artifact.
    super::compose_svg(
        diagrams,
        super::fonts::metric_fonts(),
        "Arimo",
        super::ImagePolicy::Block,
        super::ViewportPolicy::FitContent,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use little_clip_core::diagram::Format;

    fn width(svg: &str) -> f32 {
        roxmltree::Document::parse(svg)
            .unwrap()
            .root_element()
            .attribute("width")
            .unwrap()
            .parse()
            .unwrap()
    }

    #[test]
    fn timing_register_and_logic_figures_render_without_a_browser_or_node() {
        for source in [
            "{signal:[{name:'clock',wave:'p...'},{name:'bus',wave:'x34x',data:['A','B']}],head:{text:'Transaction',tick:0}}",
            "{reg:[{bits:4,name:'op'},{bits:12,name:'payload'}]}",
            "{assign:[['out',['&','a','b']]]}",
        ] {
            let rendered = super::super::render_inline(Format::Wavedrom, source, None).unwrap();
            assert!(rendered.svg.contains("<path"));
            assert!(rendered.png.len() > 1000);
            assert!(!rendered.svg.contains("<script"));
            assert!(rendered.warnings.is_empty(), "{:?}", rendered.warnings);
        }
    }

    #[test]
    fn analog_paths_and_register_collections_render_as_data() {
        let waveform = "{signal:[{name:'clock',wave:'p...'},{name:'analog',wave:['pw',{d:'M 0,0 Q 1,1 2,1 T 4,0'}]}]}";
        let trace = svg(waveform).unwrap().0;
        let document = roxmltree::Document::parse(&trace).unwrap();
        assert!(document.descendants().any(|node| {
            node.tag_name().name() == "path"
                && node.attribute("d").is_some_and(|path| path.contains('Q'))
        }));
        let collection = r#"{registers:[
            {name:'First',offset:'0x0',diagram:{reg:[{bits:8,name:'Field'}]}},
            {name:'Second',offset:'0x4',diagram:{reg:[{bits:8,name:'Another'}]}}
        ]}"#;
        let (svg, warnings) = svg(collection).unwrap();
        assert!(warnings.is_empty());
        assert!(svg.contains("translate(0 0)"));
        assert_eq!(svg.matches("xmlns:xlink=").count(), 2);
    }

    #[test]
    fn fractional_periods_and_requested_skins_change_real_geometry() {
        let source = "{signal:[{name:'clk',wave:'01010',period:1}]}";
        let normal = svg(source).unwrap().0;
        let fractional = svg(&source.replace("period:1", "period:.5")).unwrap().0;
        let narrow = svg(&source.replace("}]}", "}],config:{skin:'narrow'}}"))
            .unwrap()
            .0;
        assert!(width(&fractional) < width(&normal));
        assert!(width(&narrow) < width(&normal));
        for skin in ["dark", "lowkey", "narrower", "narrowerer"] {
            let source = source.replace("}]}", &format!("}}],config:{{skin:'{skin}'}}}}"));
            assert!(svg(&source).is_ok(), "{skin}");
        }
    }

    #[test]
    fn dark_signal_skin_keeps_dark_paper_in_exported_vectors_and_pixels() {
        let rendered = super::super::render_inline(
            Format::Wavedrom,
            "{signal:[{name:'clock',wave:'01010'}],config:{skin:'dark'}}",
            None,
        )
        .unwrap();
        let image = image::load_from_memory(&rendered.png).unwrap().to_rgba8();
        let dark = image
            .pixels()
            .filter(|pixel| pixel.0[..3].iter().all(|channel| *channel < 40))
            .count();
        assert!(dark > (image.width() * image.height()) as usize / 2);
        assert!(rendered.svg.contains("#111111"));
    }

    #[test]
    fn source_is_not_evaluated_as_javascript_and_figures_are_isolated() {
        assert!(svg("{signal:(()=>{throw 'executed'})()}").is_err());
        assert!(svg("{signal:[{name:'a',wave:'01'}],config:{skin:'file:///tmp/skin'}}").is_err());
        let source = "{signal:[{name:'a',wave:'0101'}]}";
        let first = svg(source).unwrap();
        svg("{signal:[{name:'different',wave:'p....'}],head:{text:'header'},config:{skin:'narrow'}}").unwrap();
        assert_eq!(first, svg(source).unwrap());
    }
}
