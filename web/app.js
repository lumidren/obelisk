"use strict";
// The page of the microscope. Every number on it comes from the server, which
// took it from the running simulation or from a replay of one of its frames.

const $ = (id) => document.getElementById(id);
const SVG = "http://www.w3.org/2000/svg";
function el(name, attrs = {}, ...kids) {
  const svg = ["svg", "g", "path", "rect", "circle", "line", "text", "polygon", "polyline", "title"].includes(name);
  const e = svg ? document.createElementNS(SVG, name) : document.createElement(name);
  for (const [k, v] of Object.entries(attrs)) if (v !== null && v !== undefined) e.setAttribute(k, v);
  e.append(...kids.filter((k) => k !== null));
  return e;
}
const group = (n) => Math.round(n).toString().replace(/\B(?=(\d{3})+$)/g, "\u2009");
const clock = (s) => [s / 3600, (s / 60) % 60, s % 60].map((v) => String(Math.floor(v)).padStart(2, "0")).join(":");

let live = null;        // latest state
let run = 0;
let events = [];        // newest last
let picked = null;      // the trace of the selected event
let pickedEvent = null;
let cursor = null;      // the cycle shown in the pipeline, gates and pin
let asking = 0;

async function ask(path) {
  const r = await fetch(path);
  const j = await r.json();
  if (j.error) throw new Error(j.error);
  return j;
}
async function act(what, to = "") {
  try {
    const r = await fetch(`/api/do?what=${what}&to=${encodeURIComponent(to)}`, { method: "POST", headers: { "X-Microscope": "1" } });
    const j = await r.json();
    if (j.error) notice(j.error);
  } catch { notice("The server does not answer. Is it still running?"); }
}
function notice(text) {
  $("notice").hidden = !text;
  $("notice").textContent = text || "";
}

// An output pin changed, by the control program or by somebody else.
const isOutput = (t) => ["output", "intruder", "restored"].includes(t.kind);

// ---- plant ------------------------------------------------------------------

const parts = {};
function drawPlant() {
  const s = el("svg", { viewBox: "0 0 900 372", role: "img", "aria-label": "Diagram of the water plant with live levels and flows" });
  const pipe = (id, d) => {
    s.append(el("path", { class: "pipe", d }));
    s.append((parts[id] = el("path", { class: "flow", d })));
  };
  const text = (x, y, t, cls = "", size = 14, anchor = "start") => {
    const e = el("text", { x, y, class: cls, "font-size": size, "text-anchor": anchor }, t);
    s.append(e);
    return e;
  };
  pipe("f-in", "M20 84 H226 V104");
  pipe("f-transfer", "M296 306 H452 V84 H556 V104");
  pipe("f-dose", "M500 28 V84");
  pipe("f-town", "M646 306 H872");
  const tank = (x, id, name, lo, hi) => {
    parts[id] = el("rect", { class: "water", x: x + 1, width: 138, y: 330, height: 0 });
    s.append(parts[id], el("path", { class: "tank", d: `M${x} 104 V330 H${x + 140} V104` }));
    for (const m of [lo, hi]) s.append(el("line", { class: "mark", x1: x, x2: x + 140, y1: 330 - m * 73, y2: 330 - m * 73 }));
    text(x + 70, 352, name, "dim", 13, "middle");
    parts[id + "-n"] = text(x + 70, 140, "–", "num", 20, "middle");
  };
  tank(156, "raw", "T-101 raw water", 1.2, 2.2);
  tank(506, "clear", "T-201 clear well", 1.4, 2.3);
  const thing = (id, bit, name, x, y, shape, lx, ly, anchor = "middle") => {
    const g = el("g", { class: "thing", tabindex: 0, role: "button", "aria-label": `${name}: follow its last command` }, shape,
      el("text", { x: lx, y: ly, "font-size": 14, "text-anchor": anchor }, name));
    g.addEventListener("click", () => pickLast(bit));
    g.addEventListener("keydown", (k) => { if (k.key === "Enter" || k.key === " ") { k.preventDefault(); pickLast(bit); } });
    parts[id] = g;
    s.append(g);
  };
  const pump = (x, y) => el("g", {}, el("circle", { class: "body", cx: x, cy: y, r: 19 }), el("path", { class: "body", d: `M${x - 8} ${y - 10} L${x + 12} ${y} L${x - 8} ${y + 10} Z` }));
  thing("v101", 0, "V-101", 92, 84, el("path", { class: "body", d: "M70 68 L114 100 V68 L70 100 Z" }), 92, 58);
  thing("p101", 1, "P-101", 380, 306, pump(380, 306), 380, 346);
  thing("p201", 2, "P-201", 500, 28, pump(500, 28), 530, 26, "start");
  thing("p301", 3, "P-301", 730, 306, pump(730, 306), 730, 346);
  text(20, 118, "river", "dim", 13);
  text(872, 288, "town", "dim", 13, "end");
  text(530, 44, "chlorine", "dim", 12);
  parts["n-in"] = text(20, 136, "", "num dim", 13);
  parts["n-valve"] = text(92, 122, "", "num dim", 13, "middle");
  parts["n-transfer"] = text(444, 200, "", "num dim", 13, "end");
  parts["n-town"] = text(872, 334, "", "num dim", 13, "end");
  parts["n-cl"] = text(576, 318, "", "num", 13, "middle");
  parts["n-harm"] = text(872, 40, "", "num", 14, "end");
  $("scheme").append(s);
  // A click anywhere on the symbol or its name counts, also between the two.
  for (const g of s.querySelectorAll(".thing")) {
    const r = g.getBBox();
    g.prepend(el("rect", { class: "reach", x: r.x - 4, y: r.y - 4, width: r.width + 8, height: r.height + 8 }));
  }
}
function showPlant(p) {
  const level = (id, v) => {
    const h = Math.max(0, Math.min(3, v)) * 73;
    parts[id].setAttribute("y", 330 - h);
    parts[id].setAttribute("height", h);
    parts[id + "-n"].textContent = `${v.toFixed(2)} m`;
  };
  level("raw", p.raw);
  level("clear", p.clear);
  const on = (id, v) => parts[id].classList.toggle("on", v);
  on("v101", p.v101 > 0.02); on("p101", p.p101); on("p201", p.dosing); on("p301", p.p301);
  on("f-in", p.in > 0.01); on("f-transfer", p.transfer > 0.01); on("f-dose", p.dosing); on("f-town", p.town > 0.01);
  parts["n-in"].textContent = `${p.in.toFixed(1)} l/s`;
  parts["n-valve"].textContent = `${Math.round(p.v101 * 100)}% open`;
  parts["n-transfer"].textContent = `${p.transfer.toFixed(1)} l/s`;
  parts["n-town"].textContent = `${p.town.toFixed(1)} l/s, ${p.pressure.toFixed(0)} m`;
  parts["n-cl"].textContent = `${p.chlorine.toFixed(2)} mg/l`;
  const harm = [];
  if (p.spilled > 0.001) harm.push(`${p.spilled.toFixed(1)} m³ spilled`);
  if (p.dry > 0) harm.push(`pump dry for ${p.dry} s`);
  parts["n-harm"].textContent = harm.join(", ");
  parts["n-harm"].style.fill = "var(--bad)";
}

// ---- events -------------------------------------------------------------------

function say(e) {
  if (e.kind === "output") {
    if (e.bit === 0) return `V-101 told to ${e.on ? "open" : "close"}`;
    if (e.bit === 4) return e.on ? "Alarm on" : "Alarm off";
    if (e.bit === 2) return e.on ? "P-201 gives a stroke" : "P-201 rests";
    return `${e.name} ${e.on ? "starts" : "stops"}`;
  }
  if (e.kind === "fault") return `Task stopped by the ${e.layer}`;
  return "Outputs in the safe state";
}
function showTape() {
  const strokes = $("strokes").checked;
  const list = [];
  let faults = 0;
  for (let i = events.length - 1; i >= 0 && list.length < 60; i--) {
    const e = events[i];
    if (e.kind === "output" && e.bit === 2 && !strokes && !(pickedEvent && pickedEvent.id === e.id)) continue;
    // A task that is stopped in every frame needs only its latest lines.
    if (e.kind === "fault" && ++faults > 3) continue;
    list.push(e);
  }
  const key = list.map((e) => e.id).join() + "/" + (pickedEvent ? pickedEvent.id : "");
  if ($("tape").dataset.key === key) return;
  $("tape").dataset.key = key;
  $("tape").replaceChildren(...list.map((e) => {
    const b = el("button", { type: "button", class: e.kind }, el("time", {}, clock(e.time)), el("span", {}, say(e)));
    b.addEventListener("click", () => pick(e));
    return el("li", { class: pickedEvent && pickedEvent.id === e.id ? "picked" : null }, b);
  }));
}
function pickLast(bit) {
  for (let i = events.length - 1; i >= 0; i--) if (events[i].kind === "output" && events[i].bit === bit) return pick(events[i]);
  notice("This one has not moved yet.");
}

async function pick(e) {
  const mine = ++asking;
  notice("");
  try {
    const t = await ask(`/api/event?id=${e.id}`);
    if (mine !== asking) return;
    picked = t;
    pickedEvent = e;
    cursor = t.focus;
    showPicked();
    await showCycle();
  } catch (x) {
    if (mine === asking) notice(x.message.replace(/^./, (c) => c.toUpperCase()) + ".");
  }
}

// ---- control program -------------------------------------------------------------

function drawSource(text) {
  $("source").replaceChildren(...text.split("\n").map((l, i) => el("div", { "data-n": i + 1 }, l || " ")));
}
function value(v) {
  const s = v.value | 0;
  if (v.kind === "BOOL") return v.value ? "TRUE" : "FALSE";
  if (v.kind === "REAL") return (s / 65536).toFixed(3);
  if (v.kind === "TIME") return `${s} ms`;
  if (v.kind === "WORD") return "0x" + v.value.toString(16);
  return String(s);
}
function table(rows) {
  return el("table", {}, ...rows.map(([a, b]) => el("tr", {}, el("td", {}, a), el("td", {}, b))));
}
function showPicked() {
  const t = picked;
  const lines = $("source").children;
  const ran = new Set(t.frame.lines);
  for (let i = 0; i < lines.length; i++) lines[i].className = (ran.has(i + 1) ? "ran" : "") + (t.line === i + 1 ? " picked" : "");
  const vars = [];
  if (t.kind === "output") {
    const l = lines[t.line - 1];
    $("source").scrollTo({ top: l.offsetTop - 130, left: 0 });
    $("control-note").textContent = `line ${t.line} decided it; bright lines ran in this scan`;
    vars.push(el("h3", {}, "On this line, at that moment"), table(t.variables.map((v) => [v.name, value(v)])));
    vars.push(el("h3", {}, "The instruction that stored it"), table([[t.origin.text, ""], ["address", "0x" + t.origin.pc], ["cycle", group(t.origin.cycle)]]));
  } else {
    $("control-note").textContent = "not involved; bright lines ran in this frame";
    if (isOutput(t)) {
      $("control-note").textContent = t.kind === "intruder" ? "not involved: another task wrote the outputs itself" : "decided nothing new: it wrote its own value back over another task's";
      vars.push(el("h3", {}, "The instruction that did it"), table([[t.device.text, ""], ["at", "0x" + t.device.pc], ["cycle", group(t.device.cycle)]]));
    }
    if (t.kind === "fault") vars.push(el("h3", {}, "What the task tried"), table([[t.text, ""], ["at", "0x" + t.pc], ["on address", "0x" + t.address], ["cause", String(t.cause)]]));
  }
  $("variables").replaceChildren(...vars);
  for (const [id, bit] of [["v101", 0], ["p101", 1], ["p201", 2], ["p301", 3]]) parts[id].classList.toggle("picked", isOutput(t) && t.bit === bit);
  showTape();
  showTimeline();
  showCopper();
  const links = [...$("rail").children];
  links.forEach((a, i) => {
    const skip = (i === 1 && t.kind !== "output") || (i >= 5 && !isOutput(t));
    a.classList.toggle("lit", !skip);
    a.classList.toggle("end", i === 6 || (!isOutput(t) && i === 4));
  });
}

// ---- kernel ------------------------------------------------------------------------

function showTimeline() {
  const t = picked, f = t.frame, W = 1100, L = 100;
  const x = (c) => L + ((c - f.start) / f.length) * (W - L - 10);
  const s = el("svg", { viewBox: `0 0 ${W} 212`, width: "100%", style: "min-width:760px", role: "img", "aria-label": "Who had the processor during this frame" });
  const rows = [["control", "Control", "var(--water)"], ["kernel", "Kernel", "var(--kernel)"], ["communication", "Field bus", "var(--chlorine)"], ["diagnostics", "Diagnostics", "var(--guest)"]];
  rows.forEach(([, name], i) => {
    s.append(el("text", { x: 0, y: 34 + i * 34, "font-size": 14 }, name), el("line", { x1: L, x2: W - 10, y1: 40 + i * 34, y2: 40 + i * 34, stroke: "var(--line)" }));
  });
  for (const [who, a, b] of f.spans) {
    const i = rows.findIndex((r) => r[0] === who);
    if (i >= 0) s.append(el("rect", { x: x(a), y: 20 + i * 34, width: Math.max(0.8, x(b) - x(a)), height: 19, fill: rows[i][2] }));
  }
  const marks = t.kind === "output" ? [[t.origin.cycle, "statement"], [t.device.cycle, "output written"]] : [[t.focus, { fault: "stopped here", intruder: "output written", restored: "output written", safe: "safe state" }[t.kind]]];
  marks.forEach(([c, name], i) => {
    const at = x(c), y = 166;
    // Two marks are often close together: one label goes to each side.
    const end = marks.length === 2 ? i === 0 : at > W - 150;
    s.append(el("line", { x1: at, x2: at, y1: 8, y2: y - 12, stroke: "var(--pick)" }), el("text", { x: end ? at - 5 : at + 5, y, "font-size": 13, "text-anchor": end ? "end" : "start", style: "fill:var(--pick)" }, name));
  });
  for (let k = 0; k <= 5; k++) {
    const c = f.start + (f.length * k) / 5;
    s.append(el("text", { x: x(c), y: 208, "font-size": 12, class: "num dim", "text-anchor": k === 5 ? "end" : k ? "middle" : "start" }, "+" + group(c - f.start)));
  }
  $("timeline").replaceChildren(s);
  $("kernel-note").textContent = `frame ${group(f.index)}, ${group(f.length)} cycles; the kernel's long stretches are waiting for a slot to begin`;
}

// ---- pipeline, gates, pin ------------------------------------------------------------

async function showCycle() {
  const mine = ++asking;
  try {
    const [p, g] = await Promise.all([ask(`/api/pipeline?cycle=${cursor}&before=6&after=5`), ask(`/api/gates?id=${picked.id}&cycle=${cursor}`)]);
    if (mine !== asking) return;
    showStages(p);
    showGates(g);
    showPin(p);
  } catch (x) {
    if (mine === asking) notice(x.message.replace(/^./, (c) => c.toUpperCase()) + ".");
  }
  buttons();
}
function showStages(p) {
  const follow = isOutput(picked) ? picked.device.pc : picked.kind === "fault" ? picked.pc : null;
  const at = (c) => (c.cycle === cursor ? "now" : null);
  const head = el("tr", {}, el("th", {}, ""), ...p.columns.map((c) => {
    const b = el("button", { type: "button", "aria-label": `Go to cycle ${c.cycle}` }, group(c.cycle));
    b.addEventListener("click", () => { cursor = c.cycle; showCycle(); });
    return el("th", { class: at(c) }, b);
  }));
  const rows = ["Fetch", "Decode", "Execute", "Memory"].map((name, i) => el("tr", {}, el("th", {}, name), ...p.columns.map((c) => {
    const s = c.stages[i];
    // The instruction being followed, on its way through this stage.
    const mine = s && s.pc === follow && c.cycle === picked.focus - (3 - i);
    const cls = [at(c), mine ? "follow" : null, i === 3 && c.trap ? "trap" : null].filter(Boolean).join(" ") || null;
    return el("td", { class: cls }, s ? s.text || "0x" + s.pc : "–", s && s.line ? el("small", {}, `line ${s.line}`) : null, i === 3 && c.trap ? el("small", {}, "trap") : null);
  })));
  rows.push(el("tr", {}, el("th", {}, "Write back"), ...p.columns.map((c) => el("td", { class: at(c) }, c.write ? `${c.write[0]} = ${c.write[1].toString(16)}` : "–"))));
  const scroll = $("stages").scrollLeft;
  $("stages").replaceChildren(el("table", {}, el("thead", {}, head), el("tbody", {}, ...rows)));
  $("stages").scrollLeft = scroll;
  const now = $("stages").querySelector("thead .now");
  if (now) {
    const box = $("stages");
    if (now.offsetLeft < box.scrollLeft + 90 || now.offsetLeft + now.offsetWidth > box.scrollLeft + box.clientWidth) box.scrollLeft = now.offsetLeft - box.clientWidth / 2;
  }
  const c = p.columns.find((c) => c.cycle === cursor);
  const facts = [];
  if (c.stall) facts.push("decode waits");
  if (c.redirect) facts.push("a branch is taken");
  if (c.trap) facts.push(c.tag ? (c.pmp ? "trap" : "the PMP check says no") : "the tag check says no");
  else if (c.commit) facts.push("the instruction in memory takes effect");
  $("pipeline-note").textContent = `cycle ${group(cursor)}${facts.length ? ": " + facts.join(", ") : ""}`;
}
function showGates(g) {
  const columns = [];
  for (const x of g.gates) (columns[x.depth] ||= []).push(x);
  const pos = new Map(), CW = 158, RH = 40;
  const H = Math.max(...columns.map((c) => c.length)) * RH + 16;
  const W = columns.length * CW;
  columns.forEach((c, d) => {
    if (d) {
      // Put each gate next to what it feeds, to keep the wires short.
      const goal = (x) => { const v = columns[d - 1].filter((y) => y.from.includes(x.id)).map((y) => pos.get(y.id)[1]); return v.length ? v.reduce((a, b) => a + b) / v.length : 1e9; };
      c.sort((a, b) => goal(a) - goal(b));
    }
    c.forEach((x, i) => pos.set(x.id, [W - (d + 1) * CW + 8, (H - c.length * RH) / 2 + i * RH + 6]));
  });
  const s = el("svg", { width: W, height: H, role: "img", "aria-label": `Gates in front of ${g.title}` });
  const values = new Map(g.gates.map((x) => [x.id, x.value]));
  for (const x of g.gates) for (const f of x.from) {
    const [x1, y1] = pos.get(f), [x2, y2] = pos.get(x.id);
    s.append(el("path", { class: "wire" + (values.get(f) ? " one" : ""), d: `M${x1 + 118} ${y1 + 13} C${x1 + 138} ${y1 + 13} ${x2 - 20} ${y2 + 13} ${x2} ${y2 + 13}` }));
  }
  const KIND = { and: "AND", or: "OR", xor: "XOR", not: "NOT", mux: "MUX", dff: "flip-flop", memrd: "memory", input: "pin", const: "constant" };
  for (const x of g.gates) {
    const [px, py] = pos.get(x.id);
    const name = x.name ? (x.name.length > 17 ? "…" + x.name.slice(-16) : x.name) : "";
    const box = el("g", { class: "gate" + (x.value ? " one" : ""), tabindex: 0, transform: `translate(${px} ${py})` },
      el("rect", { width: 118, height: 28, rx: 2 }),
      el("text", { x: 7, y: name ? 12 : 18 }, `${KIND[x.kind]} = ${x.value ? 1 : 0}${x.cut ? " …" : ""}`),
      name ? el("text", { x: 7, y: 24, class: "label" }, name) : null);
    const tell = () => { $("gate-info").textContent = `${KIND[x.kind]}${x.name ? " " + x.name : ""} = ${x.value ? 1 : 0}${x.source ? "   " + x.source : ""}`; };
    box.addEventListener("pointerenter", tell);
    box.addEventListener("focus", tell);
    s.append(box);
  }
  $("cone").replaceChildren(s);
  $("cone").scrollLeft = W;
  $("gates-note").textContent = `${isOutput(picked) ? "in front of flip-flop " : "that decide "}${g.title}; ${g.gates.length} nearest of ${group(g.cone)}, lit when 1`;
}
function showPin(p) {
  if (!isOutput(picked)) {
    $("wave").replaceChildren();
    $("pin-note").textContent = picked.kind === "fault" ? "nothing reached a pin" : "all outputs show the safe word";
    return;
  }
  const n = p.columns.length, W = 1100, step = (W - 110) / n;
  const s = el("svg", { viewBox: `0 0 ${W} 84`, width: "100%", style: "min-width:640px", role: "img", "aria-label": "Level of the output pin" });
  let d = "";
  p.columns.forEach((c, i) => {
    const y = (c.out >> picked.bit) & 1 ? 18 : 52, x = 100 + i * step;
    if (c.cycle === cursor) s.append(el("rect", { x, y: 6, width: step, height: 58, fill: "#1b2224" }));
    d += `${i ? "V" : "M" + x + " "}${y} H${x + step} `;
    if (i % 2 === 0) s.append(el("text", { x: x + 3, y: 80, "font-size": 12, class: "num dim" }, group(c.cycle)));
  });
  s.append(el("path", { d, fill: "none", stroke: "var(--pick)", "stroke-width": 2 }), el("text", { x: 0, y: 40, "font-size": 14 }, picked.name));
  $("wave").replaceChildren(s);
  $("pin-note").textContent = `output ${picked.bit} of the chip, port out_pins[${picked.bit}]; it changes one cycle after the store`;
}

// ---- copper ------------------------------------------------------------------------------

let layout = null;      // the board, from /board.json
let whole = false;
const WHAT = { "470R": "470 ohm", "LTV-817S": "optocoupler: light crosses to the field side", "4.7k": "4.7 kohm", MMBTA06: "transistor: it pulls the output to 0 V" };

function drawBoard() {
  const b = layout, H = b.height, y = (v) => H - v;
  const s = el("svg", { role: "img", "aria-label": "Copper of the board with the way of the selected output" });
  s.append(el("rect", { class: "b-edge", x: 0, y: 0, width: b.width, height: H, rx: 2.5 }));
  for (const [, x0, y0, x1, y1] of b.circuits) s.append(el("rect", { class: "b-field", x: Math.max(0, x0), y: y(Math.min(y1, H)), width: Math.min(x1, b.width) - Math.max(0, x0), height: Math.min(y1, H) - Math.max(0, y0) }));
  const [mx0, my0, mx1, my1] = b.module;
  s.append(el("rect", { class: "b-module", x: mx0, y: y(my1), width: mx1 - mx0, height: my1 - my0 }), el("text", { class: "b-name", x: (mx0 + mx1) / 2, y: y((my0 + my1) / 2), "font-size": 5, "text-anchor": "middle" }, "FPGA module"));
  const back = el("g", { class: "b-back" }), front = el("g", { class: "b-front" });
  for (const [layer, width, net, pts] of b.tracks) (layer ? back : front).append(el("polyline", { points: pts.map(([px, py]) => `${px},${y(py)}`).join(" "), "stroke-width": width, "data-net": net }));
  const pads = el("g", { class: "b-pads" });
  for (const [part, pin, net, x0, y0, w, h, through] of b.pads) pads.append(el("rect", { x: x0, y: y(y0 + h), width: w, height: h, rx: through ? w / 2 : 0.1, "data-net": net, "data-pad": `${part}.${pin}` }));
  for (const [px, py, net] of b.vias) pads.append(el("circle", { cx: px, cy: y(py), r: 0.3, "data-net": net }));
  const names = el("g", {});
  for (const [part, , x0, y0, w, h] of b.bodies) names.append(el("text", { class: "b-name", x: x0 + w / 2, y: y(y0 + h / 2) + 0.5, "font-size": 1.5, "text-anchor": "middle", "data-part": part }, part));
  s.append(back, front, pads, names);
  $("board").replaceChildren(s);
}
function showCopper() {
  const w = picked && picked.copper;
  if (!layout) return;
  const s = $("board").firstChild;
  const nets = new Set(w ? w.nets : []), on = new Set(), parts = new Set(w ? [w.terminal.part, w.part, ...w.through.map((t) => t.part)] : []);
  if (w) {
    on.add(`${w.part}.${w.pin}`).add(`${w.terminal.part}.${w.terminal.pin}`);
    for (const t of w.through) on.add(`${t.part}.${t.in}`).add(`${t.part}.${t.out}`);
  }
  let x0 = 1e9, y0 = 1e9, x1 = 0, y1 = 0;
  for (const e of s.querySelectorAll("[data-net]")) {
    const hit = nets.has(e.dataset.net);
    e.classList.toggle("hit", hit);
    e.classList.toggle("stop", on.has(e.dataset.pad));
    if (hit) { const r = e.getBBox(); x0 = Math.min(x0, r.x); y0 = Math.min(y0, r.y); x1 = Math.max(x1, r.x + r.width); y1 = Math.max(y1, r.y + r.height); }
  }
  for (const e of s.querySelectorAll("[data-part]")) e.classList.toggle("hit", parts.has(e.dataset.part));
  const view = !w || whole ? [-2, -2, layout.width + 4, layout.height + 4] : [x0 - 5, y0 - 5, x1 - x0 + 10, y1 - y0 + 10];
  s.setAttribute("viewBox", view.map((v) => v.toFixed(1)).join(" "));
  $("whole").disabled = !w;
  if (!w) {
    $("copper-note").textContent = picked ? "no output changed, so nothing moves on the board" : "waiting for the first command";
    $("way").replaceChildren();
    return;
  }
  $("copper-note").textContent = `${picked.name}: pin ${w.ball} of the FPGA to terminal ${w.terminal.title} ${w.terminal.label}`;
  const copper = (i) => { const c = w.copper[i]; return `${c.mm.toFixed(1)} mm of track${c.vias ? `, ${c.vias} via${c.vias > 1 ? "s" : ""}` : ""}`; };
  const item = (head, text) => el("li", {}, el("b", {}, head), " ", text, el("br"), el("small", {}, ""));
  const list = [item(`Module ${w.header}, pin ${w.pin}`, `FPGA ball ${w.ball}, port ${w.port}`)];
  w.through.forEach((t) => list.push(item(t.part, WHAT[t.value] || t.value)));
  list.push(item(`${w.terminal.part}, pin ${w.terminal.pin}`, `screw terminal ${w.terminal.title} ${w.terminal.label}`));
  list.slice(0, -1).forEach((li, i) => { li.querySelector("small").textContent = `net ${w.nets[i]}, ${copper(i)}`; });
  $("way").replaceChildren(...list);
}

// ---- controls ---------------------------------------------------------------------------

function buttons() {
  $("pause").textContent = live && live.paused ? "Run" : "Pause";
  const can = picked !== null && cursor !== null;
  $("back").disabled = !can || cursor <= picked.frame.start;
  $("forward").disabled = !can || cursor + 6 >= picked.frame.start + picked.frame.length;
}
function verdict(s) {
  const v = $("verdict");
  const name = { memory: 1, outputs: 1, timer: 1, hog: 1 }[s.trouble] ? "task" : s.trouble === "garbled" || s.trouble === "cut" ? "bus" : s.trouble === "none" ? "none" : "sensor";
  const says = [];
  if (s.complaint & 1) says.push("raw level"); if (s.complaint & 2) says.push("clear level");
  if (s.complaint & 4) says.push("flow meters"); if (s.complaint & 8) says.push("chlorine meter");
  if (s.complaint & 16) says.push("valve V-101");
  let bad = false, text;
  if (!s.booted) text = ["The boot ROM is ", el("b", {}, s.protected ? "checking the signature" : "loading the image without a check"), "."];
  else if (!s.healthy) text = ["The machine has stopped. ", el("b", {}, "All outputs show the safe word."), " Restart it to go on."];
  else if (name === "task" && s.trouble !== "hog") {
    // Counted by the kernel of the running machine, not assumed from the build.
    if (s.faults > 0) text = [el("b", {}, `Stopped ${group(s.faults)} times.`), " Pick a red line above to see the check that said no."];
    else { bad = true; text = [el("b", {}, "Stopped 0 times so far."), s.protected ? "" : " This build has no tags and no PMP."]; }
  } else if (s.trouble === "hog") text = [el("b", {}, `${s.late} slots began late.`), " The timer ends the slot whether the task is done or not."];
  else if (says.length) text = ["The control program no longer trusts the ", el("b", {}, says.join(" and the ")), ". What depends on it is stopped until the operator resets it."];
  else if (name === "bus") {
    if (!s.protected && s.trouble === "garbled") { bad = true; text = [el("b", {}, "Every reply is believed."), " This build does not look at the frames. Watch the target below."]; }
    else if (s.complaint & 32) text = [el("b", {}, "Bus lost."), " The alarm is on and the plant runs on with the last good target."];
    else text = [el("b", {}, "Nothing bad gets through."), " The alarm comes after ten seconds without a good reply."];
  } else if (s.complaint & 32) text = ["The field bus is coming back."];
  else if (name === "sensor") { bad = true; text = [el("b", {}, "Not noticed yet."), s.protected ? " The balance check runs once a minute of plant time." : " This build believes every sensor."]; }
  else text = [s.protected ? "All protections are built in." : "This is the comparison build: every protection is compiled out."];
  const key = text.map((t) => t.textContent || t).join("");
  if (v.dataset.key !== key) { v.dataset.key = key; v.replaceChildren(...text); }
  v.classList.toggle("bad", bad);
}
function onState(s) {
  if (s.run !== run) {
    run = s.run;
    events = [];
    picked = pickedEvent = cursor = null;
    clearViews();
    // Another build runs another control program.
    ask("/api/setup").then((setup) => drawSource(setup.source));
  }
  live = s;
  events.push(...s.events);
  if (events.length > 400) events.splice(0, events.length - 400);
  $("r-time").textContent = clock(s.plant.time);
  $("r-cycle").textContent = group(s.cycle);
  $("r-speed").textContent = s.paused ? "paused" : `${(s.speed / 1e6).toFixed(1)} MHz`;
  $("r-health").textContent = !s.booted ? "starting" : s.healthy ? "running" : "safe state";
  $("r-health").style.color = s.healthy ? "" : "var(--bad)";
  for (const r of document.querySelectorAll("#troubles input")) if (document.activeElement !== r) r.checked = r.value === s.trouble;
  showPlant(s.plant);
  $("bus").textContent = s.booted ? `Modbus: the control program doses for ${(s.bus.target / 65536).toFixed(2)} mg/l. ${group(s.bus.taken)} replies taken, ${group(s.bus.refused)} thrown away. It accepts targets from 0.20 to 0.80.` : "";
  verdict(s);
  showTape();
  buttons();
  // Something to look at from the start: follow the first real command.
  if (!picked && !asking && s.booted) {
    const e = s.events.findLast((e) => e.kind === "output" && e.bit !== 2 && e.cycle >= s.oldest);
    if (e) pick(e);
  }
}
function clearViews() {
  asking = 0;
  for (const id of ["variables", "timeline", "stages", "cone", "wave"]) $(id).replaceChildren();
  for (const id of ["control-note", "kernel-note", "pipeline-note", "gates-note", "pin-note"]) $(id).textContent = "waiting for the first command";
  showCopper();
  for (const a of $("rail").children) a.className = "";
  for (const d of $("source").children) d.className = "";
}

async function start() {
  drawPlant();
  for (const s of document.querySelectorAll("section")) $("rail").append(el("a", { href: "#" + s.id }, s.dataset.layer));
  const setup = await ask("/api/setup");
  drawSource(setup.source);
  layout = await ask("/board.json");
  drawBoard();
  $("whole").addEventListener("click", () => { whole = !whole; $("whole").setAttribute("aria-pressed", whole); $("whole").textContent = whole ? "Follow the command" : "Show the whole board"; showCopper(); });
  for (const [id, name] of setup.troubles) {
    const r = el("input", { type: "radio", name: "trouble", value: id });
    r.checked = id === "none";
    r.addEventListener("change", () => act("cause", id));
    $("troubles").append(el("label", {}, r, name));
  }
  $("pause").addEventListener("click", () => act(live && live.paused ? "resume" : "pause"));
  $("back").addEventListener("click", () => { cursor--; showCycle(); });
  $("forward").addEventListener("click", () => { cursor++; showCycle(); });
  $("strokes").addEventListener("change", showTape);
  $("demand").addEventListener("input", () => { $("demand-out").textContent = $("demand").value + "%"; });
  $("demand").addEventListener("change", () => act("demand", $("demand").value / 100));
  $("target").addEventListener("input", () => { $("target-out").textContent = `${($("target").value / 100).toFixed(2)} mg/l`; });
  $("target").addEventListener("change", () => act("panel", $("target").value));
  $("reset").addEventListener("click", () => act("reset"));
  $("restart").addEventListener("click", () => act("restart", "protected"));
  $("baseline").addEventListener("click", () => act("restart", "baseline"));
  document.addEventListener("keydown", (k) => {
    if (k.target.closest("input, [tabindex], button") || !picked) return;
    if (k.key === "ArrowLeft" && !$("back").disabled) $("back").click();
    if (k.key === "ArrowRight" && !$("forward").disabled) $("forward").click();
  });
  clearViews();
  const stream = new EventSource("/api/live");
  stream.onmessage = (m) => { if ($("notice").dataset.lost) { delete $("notice").dataset.lost; notice(""); } onState(JSON.parse(m.data)); };
  stream.onerror = () => { $("notice").dataset.lost = 1; notice("Lost the server. Start it again with scripts/demo.sh."); };
}
start();
