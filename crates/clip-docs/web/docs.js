const menu = document.querySelector('#menu');
const sidebar = document.querySelector('#sidebar');
menu.addEventListener('click', () => {
  const open = sidebar.classList.toggle('open');
  menu.setAttribute('aria-expanded', String(open));
  if (open) guideSearch.focus();
});
sidebar.addEventListener('click', event => {
  if (event.target.closest('a')) {
    sidebar.classList.remove('open');
    menu.setAttribute('aria-expanded', 'false');
  }
});

const guideSearch = document.querySelector('#guides');
guideSearch.hidden = false;
guideSearch.addEventListener('input', () => {
  const query = guideSearch.value.trim().toLowerCase();
  for (const group of sidebar.querySelectorAll('section')) {
    for (const link of group.querySelectorAll('a')) {
      link.hidden = (!query && link.hasAttribute('data-topic')) ||
        !link.textContent.toLowerCase().includes(query);
    }
    group.hidden = !group.querySelector('a:not([hidden])');
  }
  document.querySelector('#no-guides').hidden = !!sidebar.querySelector('a:not([hidden])');
});
sidebar.querySelector('[aria-current]')?.scrollIntoView({ block: 'nearest' });

// Dotted extensions are exact. Plain text also finds format and section names.
function matches(link, query) {
  const names = link.dataset.names.toLowerCase();
  const tokens = names.split(/\s+/);
  if (!query.startsWith('.') &&
      (link.textContent.toLowerCase().includes(query) || names.includes(query))) return true;
  const ports = /(?:^|\.)s(\d+)p$/.exec(query);
  if (ports && tokens.includes('.s1p')) return +ports[1] >= 1 && +ports[1] <= 128;
  if (tokens.includes('.so.n') && query.includes('.so.')) return true;
  const filename = tokens.includes('.pcap') ? query.replace(/\.(gz|zst|zstd|lz4)$/, '') : query;
  return tokens.some(name => {
    const pattern = name.endsWith('.n') ? filename.replace(/\.\d+$/, '.n') : filename;
    return pattern === name || (name.startsWith('.') && pattern.endsWith(name));
  });
}

function catalog() {
  const groups = document.querySelectorAll('.directory');
  const controls = document.querySelector('#filter').content.cloneNode(true);
  const input = controls.querySelector('input');
  const count = controls.querySelector('output');
  const empty = controls.querySelector('#empty');
  const extensions = new Set();
  for (const link of document.querySelectorAll('[data-names]')) {
    for (const name of link.dataset.names.toLowerCase().split(/\s+/)) {
      if (name.startsWith('.')) extensions.add(name);
    }
  }
  groups[0].before(controls);
  function update() {
    const text = input.value.toLowerCase().trim();
    const query = extensions.has('.' + text) ? '.' + text : text;
    let visible = 0;
    for (const group of groups) {
      const before = visible;
      const entire = group.querySelector('h2').textContent.toLowerCase().includes(query);
      for (const link of group.querySelectorAll('[data-names]')) {
        link.hidden = !entire && !matches(link, query);
        if (!link.hidden) visible++;
      }
      group.hidden = visible === before;
    }
    count.textContent = visible + (visible === 1 ? ' entry' : ' entries');
    empty.hidden = visible !== 0;
  }
  input.addEventListener('input', update);
  update();
}

if (document.body.classList.contains('catalog')) catalog();

let renderer;
let live;
function loadRenderer() {
  renderer ??= import('./clip_docs.js').then(async web => {
    await web.default();
    return web.Strip;
  });
  return renderer;
}

// The preview service retains four sessions. Keep the last painted frame on
// older rows until the pointer returns, without polling an evicted session.
const active = new Set();
function activate(node) {
  active.delete(node);
  active.add(node);
  if (active.size > 4) active.delete(active.values().next().value);
}

// A frame has one modifier state. Submit clicks before keyboard commands
// so a quick click followed by S splits at the newly selected position.
function takeFrame(queue) {
  const modifiers = queue[0]?.[3] ?? 0;
  let count = 0;
  while (count < 64 && queue[count]?.[3] === modifiers) {
    const kind = queue[count++][0];
    if (kind === 'edit' || kind.endsWith('up') || kind.endsWith('down')) break;
  }
  const events = queue.splice(0, count).map(([kind, x, y]) => [kind, x, y]);
  return {modifiers, events};
}

async function mount(node, signal) {
  const canvas = node.querySelector('canvas');
  const status = node.querySelector('.status');
  const key = node.dataset.strip;
  const timeline = key === 'screen-viewer-timeline';
  const screen = node.classList.contains('screen-example');
  let strip, timer, resize;
  signal.addEventListener('abort', () => {
    active.delete(node);
    clearTimeout(timer);
    resize?.disconnect();
    if (strip) {
      strip.free();
      canvas.getContext('webgl2')?.getExtension('WEBGL_lose_context')?.loseContext();
      canvas.replaceWith(canvas.cloneNode(false));
    }
    node.classList.remove('ready', 'live');
    status.textContent = 'Loading preview…';
  }, {once: true});
  try {
    live ??= fetch('live.json').then(response => response.json()).catch(() => false);
    const [Strip, interactive, frame] = await Promise.all([
      loadRenderer(), live, fetch('strips/' + key + '.egui', {signal}),
    ]);
    if (!frame.ok) throw Error('Missing example');
    const bytes = await new Response(frame.body.pipeThrough(new DecompressionStream('gzip'))).arrayBuffer();
    if (signal.aborted) return;
    strip = new Strip(canvas);
    strip.draw(new Uint8Array(bytes));
    if (!interactive) {
      node.classList.add('ready');
      status.textContent = 'Static preview · Open the live server to interact';
      return;
    }
    let session, busy = false, until = 0;
    const queue = [];
    let width = screen ? 1200 : 900, lastWidth;
    const scale = Math.min(2, Math.max(1, window.devicePixelRatio));
    async function update() {
      clearTimeout(timer);
      if (busy || signal.aborted || (!active.has(node) && !queue.length)) return;
      busy = true;
      const requested = screen ? 1200 : Math.max(340, Math.min(3840, Math.round(canvas.clientWidth)));
      try {
        const response = await fetch('strip/' + key, {
          method: 'POST', headers: {'Content-Type':'application/json'},
          body: JSON.stringify({session, width: requested, scale, ...takeFrame(queue)}),
          signal,
        });
        if (!response.ok) throw Error('Preview stopped responding');
        const data = new Uint8Array(await response.arrayBuffer());
        if (signal.aborted) return;
        session = response.headers.get('X-Strip-Session');
        strip.draw(data);
        width = requested;
        status.textContent = screen ? 'Live example · Click to focus. Desktop services are disconnected.' :
          'Live in Files · Pointer controls enabled';
        node.classList.add('ready', 'live');
        if (queue.length || performance.now() < until) {
          timer = setTimeout(update, queue.length ? 0 : canvas.matches(':hover') ? 45 : 220);
        }
      } catch (error) {
        if (!signal.aborted) {
          node.classList.add('ready');
          node.classList.remove('live');
          status.textContent = 'Connection interrupted. Move over the example to reconnect.';
          session = null;
        }
      } finally {
        busy = false;
      }
    }
    function submit(kind, x, y, event) {
      activate(node);
      if (kind === 'move' && queue.at(-1)?.[0] === 'move') queue.pop();
      const mask = timeline && event ? (event.shiftKey ? 1 : 0) |
        (event.ctrlKey || event.metaKey ? 2 : 0) | (event.altKey ? 4 : 0) : 0;
      queue.push([kind, x, y, mask]);
      until = performance.now() + (kind === 'leave' ? 350 : 1500);
      update();
    }
    if (screen) {
      canvas.tabIndex = 0;
      canvas.addEventListener('contextmenu', event => event.preventDefault(), {signal});
      canvas.addEventListener('wheel', event => {
        if (document.activeElement !== canvas || event.ctrlKey) return;
        event.preventDefault();
        submit('wheel', -event.deltaX, -event.deltaY, event);
      }, {signal, passive: false});
      canvas.addEventListener('keydown', event => {
        if (event.altKey || event.isComposing) return;
        const command = event.ctrlKey || event.metaKey;
        const shortcuts = command ? 'bdzy' : 'abdfglqs23456789';
        if (timeline && event.key.length === 1 && shortcuts.includes(event.key.toLowerCase())) {
          submit('edit', event.key.codePointAt(0), 0, event);
        } else if (command && !(timeline && ['ArrowUp', 'ArrowDown'].includes(event.key))) return;
        else if (event.key === 'Escape') return canvas.blur();
        else if (event.key.length === 1) submit('char', event.key.codePointAt(0), 0);
        else if (['Backspace', 'Enter', 'Delete', 'ArrowLeft', 'ArrowRight', 'ArrowUp', 'ArrowDown'].includes(event.key)) {
          submit(event.key, 0, 0, event);
        } else return;
        event.preventDefault();
      }, {signal});
    }
    for (const action of ['move','down','up','leave','cancel']) {
      canvas.addEventListener('pointer' + action, event => {
        if (!event.isPrimary || (action === 'down' && (!screen && event.button !== 0 || event.button > 2))) return;
        if (action === 'down') {
          if (screen) canvas.focus({preventScroll:true});
          canvas.setPointerCapture(event.pointerId);
        }
        const bounds = canvas.getBoundingClientRect();
        const x = (event.clientX - bounds.left) * width / bounds.width;
        const y = (event.clientY - bounds.top) * width / bounds.width;
        const prefix = screen && event.button === 1 ? 'middle-' : screen && event.button === 2 ? 'right-' : '';
        submit(action === 'cancel' ? 'leave' : prefix + action, x, y, event);
      }, {signal});
    }
    resize = new ResizeObserver(() => {
      if (lastWidth === canvas.clientWidth) return;
      lastWidth = canvas.clientWidth;
      activate(node);
      until = performance.now() + (key === 'screen-viewer-video' ? 8500 : 4000);
      update();
    });
    resize.observe(canvas);
  } catch (error) {
    if (signal.aborted) return;
    console.error(error);
    status.textContent = 'Preview unavailable. This example requires WebAssembly and WebGL 2.';
  }
}

// A long section may contain over a hundred strips. Reserve their space but
// retain a WebGL context only for rows in or just outside the viewport.
const mounted = new Map();
const nearby = new IntersectionObserver(entries => {
  for (const {target, isIntersecting} of entries) {
    if (isIntersecting && !mounted.has(target)) {
      const controller = new AbortController();
      mounted.set(target, controller);
      mount(target, controller.signal);
    } else if (!isIntersecting) {
      mounted.get(target)?.abort();
      mounted.delete(target);
    }
  }
}, {rootMargin: '120px 0px'});
for (const node of document.querySelectorAll('[data-strip]')) nearby.observe(node);
