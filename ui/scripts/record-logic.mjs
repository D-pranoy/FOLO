#!/usr/bin/env node
// Records what the functions of web/studio.js answer to a fixed set of inputs,
// for the tests of their ports in src/lib/logic (RB-11 step 4). The script runs
// the real studio.js in Node with stubs in place of the DOM.
//
//   node scripts/record-logic.mjs     rewrites src/lib/logic/fixtures/legacy.json
//
// The inputs are seeded, so the same studio.js always gives the same file.

import { readFileSync, writeFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import vm from "node:vm";

const STUDIO = new URL("../../web/studio.js", import.meta.url);
const OUT = new URL("../src/lib/logic/fixtures/legacy.json", import.meta.url);

// Stands in for any DOM object: every property is another stub, and calling one
// returns a stub
function stub() {
  return new Proxy(function () {}, {
    get(_, key) {
      if (key === Symbol.toPrimitive) return (hint) => (hint === "number" ? 0 : "");
      if (key === Symbol.iterator) return function* () {};
      if (key === "then") return undefined;
      return stub();
    },
    set: () => true,
    apply: () => stub(),
    construct: () => stub(),
  });
}

function loadStudio() {
  const source = readFileSync(STUDIO, "utf8");
  const start = /\ninit\(\);\s*$/;
  if (!start.test(source)) throw new Error('web/studio.js no longer ends with "init();": update record-logic.mjs');

  // Elements the recorded functions read back; any other selector gets a stub
  const elements = new Map();
  const document = new Proxy(
    {},
    { get: (_, key) => (key === "querySelector" ? (sel) => elements.get(sel) ?? stub() : stub()) },
  );
  const context = {
    console,
    document,
    elements,
    localStorage: stub(),
    navigator: stub(),
    location: stub(),
    crypto: { randomUUID: () => "00000000-0000-4000-8000-000000000000" },
    fetch: () => new Promise(() => {}),
    setTimeout: () => 0,
    clearTimeout: () => {},
    requestAnimationFrame: () => 0,
    matchMedia: () => stub(),
    ResizeObserver: function () {},
    EventSource: function () {},
  };
  context.window = context;
  vm.createContext(context);
  vm.runInContext(source.replace(start, "\n"), context);
  const run = (code, input) => {
    context.input = JSON.stringify(input ?? null);
    const out = vm.runInContext(`{ const x = JSON.parse(input); JSON.stringify((${code}) ?? null); }`, context);
    return JSON.parse(out);
  };
  // What would touch the page or the server only counts ids and toasts
  run(`(() => {
    renderList = renderInspector = commit = updateListRow = changed = syncInspector = () => {};
    updateAmbientStatus = syncBrightness = () => {};
    toast = () => {};
    let ids = 0;
    newId = () => 'id' + (++ids);
    globalThis.resetIds = () => { ids = 0; };
    // The studio's page leaves a new segment's lane to the server, which gives -1
    globalThis.withLane = (s) => ({ lane: -1, ...s });
  })()`);
  return run;
}

// mulberry32: small, seeded and the same everywhere
function random(seed) {
  const next = () => {
    let t = (seed += 0x6d2b79f5);
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
  const int = (lo, hi) => lo + Math.floor(next() * (hi - lo + 1));
  const pick = (list) => list[int(0, list.length - 1)];
  return { int, pick, chance: (p) => next() < p };
}

const LED_COUNTS = [1, 2, 3, 4, 5, 8, 30, 61, 144, 300];
const TRIGGERS = ["level", "hits", "beat"];
const NAMES = ["Lows", "Lows 2", "Lows 3", "Mids", "Mids 1", "Mids 2", "Highs 4", "Lowsy", "Bass", "Mid", "Air 2"];
const FREQS = [10, 20, 35, 60, 150, 249, 250, 251, 500, 2000, 4000, 6000, 16000, 24000];

function makeSegment(r, id, leds) {
  const start = r.int(0, leds - 1);
  const [a, b] = [r.pick(FREQS), r.pick(FREQS)];
  const trigger = r.pick(TRIGGERS);
  const threshold = trigger === "hits" ? r.int(0, 20) : r.int(-90, -20);
  const seg = {
    id,
    name: r.pick(NAMES),
    enabled: r.chance(0.9),
    solo: r.chance(0.1),
    start,
    end: Math.min(leds - 1, start + r.int(0, Math.ceil(leds / 2))),
    freq_lo: Math.min(a, b),
    freq_hi: Math.max(a, b, Math.min(a, b) * 1.5),
    trigger,
    beats: r.pick([0.5, 1, 2, 4]),
    threshold,
    ceiling: threshold + r.int(1, 30),
    gain: r.pick([0.5, 1, 2]),
    curve: r.pick([1, 1.6]),
    attack: r.pick([0, 15, 250]),
    release: r.pick([45, 200, 900]),
    floor: r.pick([0, 0.06]),
    mode: r.pick(["fill", "pulse", "spectrum", "wipe"]),
    direction: r.pick(["forward", "center"]),
    peak: r.chance(0.2),
    speed: r.pick([0, 120, 600]),
    width: r.pick([20, 100]),
    palette: r.pick([["#0033CC"], ["#FF3399", "#FF00FF"]]),
    lane: r.pick([-1, -1, -1, 0, 1, 2, 5]),
  };
  return seg;
}

const makeSegments = (r, leds, max = 7) =>
  Array.from({ length: r.int(0, max) }, (_, i) => makeSegment(r, `s${i}`, leds));

const times = (n, make) => Array.from({ length: n }, (_, i) => make(i));

function enforceCases(run, r) {
  const keys = [null, "start", "end", "freq_lo", "freq_hi", "threshold", "ceiling"];
  const wild = [-200, -121, -120, -119.5, -60, -1, -0.5, 0, 0.4, 1, 9, 10.1, 39, 40, 41, 100, 24000, 30000];
  return times(140, (i) => {
    const leds = r.pick(LED_COUNTS);
    const seg = makeSegment(r, "s0", leds);
    for (const key of keys.slice(1)) if (r.chance(0.35)) seg[key] = r.pick(wild);
    const input = { leds, seg, key: keys[i % keys.length] };
    const output = run(`(config = { led_count: x.leds, segments: [x.seg] }, enforce(x.seg, x.key), x.seg)`, input);
    return { input, output };
  });
}

function triggerCases(run, r) {
  return times(60, () => {
    const leds = r.pick(LED_COUNTS);
    const seg = makeSegment(r, "s0", leds);
    // null: the engine has sent no average yet
    const average = r.pick([null, -100, -71.3, -48.25, -20, -3, 0]);
    const input = { leds, seg, trigger: r.pick(TRIGGERS), average };
    const output = run(
      `(() => {
        config = { led_count: x.leds, segments: [x.seg] };
        selectedId = x.seg.id;
        live.levels = x.average === null ? {} : { [x.seg.id]: [0, 0, x.average] };
        setValue('trigger', x.trigger);
        return x.seg;
      })()`,
      input,
    );
    return { input, output };
  });
}

function limitCases(run) {
  return TRIGGERS.map((trigger) => ({ input: { trigger }, output: run("dbLimits(x)", { trigger }) }));
}

function laneCases(run, r) {
  return times(50, () => {
    const leds = r.pick([8, 30, 61]);
    const segments = makeSegments(r, leds, 9).map(({ id, start, end, lane }) => ({ id, start, end, lane }));
    const id = segments.length && r.chance(0.8) ? r.pick(segments).id : null;
    // The rows when the drag started, then the dragged segment moves
    const dragged = segments.map((s) => (s.id === id ? { ...s, start: 0, end: r.int(0, leds - 1) } : s));
    const input = { segments, dragged, id, row: r.int(0, 3) };
    const output = run(
      `(() => {
        const use = (list) => (config = { led_count: 61, segments: JSON.parse(JSON.stringify(list)) });
        use(x.segments);
        const computed = computeLanes(x.id);
        settleLanes(x.id);
        const settled = config.segments;
        use(x.segments);
        const base = computeLanes();
        use(x.dragged);
        pinLanes(base, x.id, x.row);
        return { computed, settled, base, pinned: config.segments };
      })()`,
      input,
    );
    return { input, output };
  });
}

// Bands whose middle is exactly on a border between kinds or colour ranges
const BORDERS = [125, 250, 1000, 3000].map((lo) => ({ freq_lo: lo, freq_hi: lo * 4 }));
BORDERS.push({ freq_lo: 2000, freq_hi: 8000 });

function kindCases(run, r) {
  const borders = BORDERS.map((band) => {
    const seg = { ...makeSegment(r, "s0", 61), ...band, name: "Custom" };
    return { input: seg, output: run("kindOf(x)", seg) };
  });
  const random = times(50, () => {
    const seg = makeSegment(r, "s0", 61);
    if (r.chance(0.5)) seg.name = "Custom";
    return { input: seg, output: run("kindOf(x)", seg) };
  });
  return [...borders, ...random];
}

function addCases(run, r) {
  return times(80, (i) => {
    const leds = r.pick(LED_COUNTS);
    const segments = makeSegments(r, leds, i % 2 ? 2 : 5);
    const selected = segments.length && r.chance(0.6) ? r.pick(segments).id : null;
    const input = { leds, segments, selected, kind: r.pick(["Lows", "Mids", "Highs"]) };
    const output = run(
      `(() => {
        config = { led_count: x.leds, segments: JSON.parse(JSON.stringify(x.segments)) };
        const range = freeLedRange();
        resetIds();
        selectedId = x.selected;
        addKind(x.kind);
        const added = config.segments.length > x.segments.length ? config.segments.map(withLane) : null;
        config = { led_count: x.leds, segments: JSON.parse(JSON.stringify(x.segments)) };
        resetIds();
        addSegment();
        return { range, added, segment: withLane(config.segments.at(-1)), palettes: NEW_PALETTES.map((p) => PRESETS[p]) };
      })()`,
      input,
    );
    const { palettes, ...rest } = output;
    return { input: { ...input, palettes }, output: rest };
  });
}

function splitCases(run) {
  const inputs = [1, 3, 8, 61, 300].flatMap((leds) => [0, 1, 2, 6.6, 7, 16, 40].map((count) => ({ count, leds })));
  return inputs.map((input) => {
    const output = run(
      `(() => {
        config = { led_count: x.leds, segments: [] };
        resetIds();
        autoSplit(x.count);
        return { segments: config.segments.map(withLane), colors: PRESETS['Deep Night'] };
      })()`,
      input,
    );
    return { input: { ...input, colors: output.colors }, output: output.segments };
  });
}

function brightnessCases(run) {
  const percents = [-10, ...times(101, (i) => i), 105];
  const masters = [0, 0.00001, 0.0004, 0.01, 0.2, 0.217637, 0.5, 0.73, 0.999, 1];
  return {
    fromPercent: percents.map((input) => ({
      input,
      output: run("(config = { master: 1 }, setBrightness(x), config.master)", input),
    })),
    fromScale: masters.map((input) => ({
      input,
      output: run("(config = { master: x }, brightnessPercent())", input),
    })),
  };
}

function colourCases(run, r) {
  return times(30, (i) => {
    const segments = makeSegments(r, 61, 5);
    if (i === 0) segments.push(...BORDERS.map((band, n) => ({ ...makeSegment(r, `b${n}`, 61), ...band })));
    const output = run(
      `(config = { segments: x }, COLOR_RANGES.map(([, lo, hi]) => segmentsIn(lo, hi).map((s) => s.id)))`,
      segments,
    );
    return { input: segments, output };
  });
}

function reactiveCases(run, r) {
  const presets = run("REACTIVE_ALL.map(({ range, response }) => ({ range, response }))");
  const changes = [
    {},
    { attack: 0.005 },
    { release: 0.02 },
    { freq_lo: 1 },
    { threshold: 0.009 },
    { beats: 4 },
    { beats: 2 },
    { trigger: "hits" },
    { mode: "fire" },
    { peak: true },
    { speed: 5 },
  ];
  return presets.flatMap((preset, i) =>
    [changes[0], changes[1 + (i % (changes.length - 1))]].flatMap((change) => {
      const seg = { ...makeSegment(r, "s0", 61), ...preset.range, ...preset.response };
      for (const [key, value] of Object.entries(change)) {
        seg[key] = typeof value === "number" && key !== "beats" ? seg[key] + value : value;
      }
      return [false, true].map((keep) => {
        const input = { seg, preset, keep };
        const output = run(
          `(() => {
            let pressed;
            config = { segments: [x.seg] };
            selectedId = x.seg.id;
            reactiveScope = 'selected';
            elements.set('#rx-keep', { checked: x.keep });
            reactiveTiles = [[x.preset, { setAttribute: (_, value) => { pressed = value === 'true'; } }]];
            syncReactive();
            return pressed;
          })()`,
          input,
        );
        return { input, output };
      });
    }),
  );
}

function presetCases(run, r) {
  return times(80, (i) => {
    const built = makeSegments(r, 61, 3);
    const segments = structuredClone(built);
    if (segments.length && r.chance(0.7)) {
      const seg = r.pick(segments);
      const key = r.pick(["start", "beats", "attack", "width", "gain", "trigger", "speed", "name"]);
      if (key === "trigger") seg.trigger = r.pick(TRIGGERS);
      else if (key === "name") seg.name = "Renamed";
      else seg[key] += r.pick([0.005, 0.02, 1]);
    }
    if (r.chance(0.1)) segments.pop();
    if (r.chance(0.1)) segments.reverse();
    const input = { segments, built };
    const output = run(
      `(config = { led_count: 61, segments: x.segments }, presetMatches({ id: 'case${i}', build: () => x.built }))`,
      input,
    );
    return { input, output };
  });
}

function idleCases(run) {
  const seconds = [0, 1, 1.5, 2, 2.5, 4, 6.5, 9, 12.5, 37.5, 59, 60, 61, 75, 90, 100, 150, 240, 450, 599, 600, 3600];
  return seconds.map((input) => {
    const output = run(
      `(() => {
        const made = () => ({ style: { setProperty() {} }, setAttribute() {}, classList: { toggle() {} } });
        elements.set('#ambient', made());
        elements.set('#ambient-dot', made());
        config = { reactive: 'auto', ambient: { color: '#000080', style: 'solid', level: 0.5, idle_after: x } };
        ambientRefs = { modes: [], swatches: [], styles: [], custom: {}, level: {}, levelOut: {}, idle: {},
          idleOut: {}, idleRow: {} };
        syncAmbient();
        return { step: ambientRefs.idle.value, text: ambientRefs.idleOut.textContent };
      })()`,
      input,
    );
    return { input, output };
  });
}

export function record() {
  const run = loadStudio();
  // A seed per group, so a new case in one doesn't change the others
  return {
    limits: limitCases(run),
    enforce: enforceCases(run, random(1)),
    trigger: triggerCases(run, random(2)),
    lanes: laneCases(run, random(3)),
    kind: kindCases(run, random(4)),
    add: addCases(run, random(5)),
    split: splitCases(run),
    brightness: brightnessCases(run),
    colour: colourCases(run, random(6)),
    reactive: reactiveCases(run, random(7)),
    preset: presetCases(run, random(8)),
    idle: idleCases(run),
  };
}

// One case per line, so a change of behaviour reads as a diff of its cases
export function serialise(recorded) {
  const list = (cases) => `[\n${cases.map((c) => JSON.stringify(c)).join(",\n")}\n]`;
  const group = (value) =>
    Array.isArray(value)
      ? list(value)
      : `{\n${Object.entries(value)
          .map(([name, cases]) => `"${name}": ${list(cases)}`)
          .join(",\n")}\n}`;
  const groups = Object.entries(recorded).map(([name, value]) => `"${name}": ${group(value)}`);
  return `{\n${groups.join(",\n")}\n}\n`;
}

if (process.argv[1] === fileURLToPath(import.meta.url)) writeFileSync(OUT, serialise(record()));
