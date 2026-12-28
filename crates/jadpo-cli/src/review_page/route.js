// The flow chart's lines (area 17, "The web view"; chunk U1): each edge of
// the change's graph laid in the gutters between the chart's columns and
// through the gaps between its nodes, so no line passes over a node it
// doesn't join. Pure geometry: the page measures its nodes and draws what
// this lays, and route.test.mjs runs it as it ships.
const Route = (() => {
  'use strict';

  const MARGIN = 9;   // a lane's least distance from a column
  const SPACING = 7;  // between lanes, at most
  const INSET = 12;   // a port's least distance from a node's corner
  const PORT = 7;     // between ports on one side of a node, at most
  const BELOW = 15;   // a crossing under a column's last node
  const STEP = 4;     // between crossings that share a gap, at most

  const mid = (n) => (n.y0 + n.y1) / 2;
  const span = (lane) => [Math.min(...lane.ys), Math.max(...lane.ys)];
  const inside = (y, [a, b]) => y > a + 0.5 && y < b - 0.5;
  const overlaps = (a, b) => a[0] < b[1] + 10 && b[0] < a[1] + 10;

  // columns: [{ nodes: [{ key, x0, y0, x1, y1 }] }], left to right, every
  // box in the chart's own coordinates; edges: [{ id, from, to }]; width:
  // the chart's, whose right edge bounds the last gutter. Each edge comes
  // back as its corners, from the side of the node it leaves to the side
  // of the node it enters (`enter` says which).
  function lay(columns, edges, width) {
    const at = new Map();
    columns.forEach((col, c) => col.nodes.forEach((n, i) => at.set(n.key, { ...n, c, i })));
    const left = columns.map((col) => Math.min(...col.nodes.map((n) => n.x0)));
    const right = columns.map((col) => Math.max(...col.nodes.map((n) => n.x1)));
    const gutter = (g) => [right[g], g + 1 < columns.length ? left[g + 1] : width];

    // Each edge's way: the gutters it runs down, the lane it takes in each,
    // and the columns it crosses between them.
    const plans = [];
    for (const e of edges) {
      const u = at.get(e.from);
      const v = at.get(e.to);
      if (!u || !v || u === v) continue;
      const gutters = [];
      if (v.c > u.c) {
        for (let g = u.c; g < v.c; g++) gutters.push({ g, key: (g === u.c ? 'out ' + u.key : 'via ' + e.id) });
        plans.push({ e, u, v, gutters, exit: 'right', enter: 'left', crosses: gutters.slice(1).map(({ g }) => g) });
      } else if (v.c < u.c) {
        for (let g = u.c - 1; g >= v.c; g--) gutters.push({ g, key: (g === u.c - 1 ? 'back ' + u.key : 'viab ' + e.id) });
        plans.push({ e, u, v, gutters, exit: 'left', enter: 'right', crosses: gutters.slice(0, -1).map(({ g }) => g) });
      } else {
        gutters.push({ g: u.c, key: 'self ' + u.key });
        plans.push({ e, u, v, gutters, exit: 'right', enter: 'right', crosses: [] });
      }
    }

    // Ports start at each node's middle; they are spread once the lanes
    // are placed.
    const port = new Map();
    const portOf = (plan, end) => port.get(end === 'out' ? plan.u.key + ' ' + plan.exit + ' ' + plan.gutters[0].key : plan.v.key + ' ' + plan.enter + ' in ' + plan.e.id);
    for (const plan of plans) {
      port.set(plan.u.key + ' ' + plan.exit + ' ' + plan.gutters[0].key, mid(plan.u));
      port.set(plan.v.key + ' ' + plan.enter + ' in ' + plan.e.id, mid(plan.v));
    }

    // Where each crossing goes through its column: the gap nearest the
    // line straight from one end to the other.
    const gaps = columns.map((col) => {
      const out = [];
      for (let i = 0; i + 1 < col.nodes.length; i++) {
        out.push({ y: (col.nodes[i].y1 + col.nodes[i + 1].y0) / 2, room: col.nodes[i + 1].y0 - col.nodes[i].y1 });
      }
      const last = col.nodes[col.nodes.length - 1];
      out.push({ y: last.y1 + BELOW, room: Infinity });
      return out;
    });
    const shared = new Map();
    for (const plan of plans) {
      const y1 = portOf(plan, 'out');
      const y2 = portOf(plan, 'in');
      plan.at = plan.crosses.map((c, k) => {
        const ideal = y1 + ((y2 - y1) * (k + 1)) / (plan.crosses.length + 1);
        let best = 0;
        gaps[c].forEach((gap, i) => { if (Math.abs(gap.y - ideal) < Math.abs(gaps[c][best].y - ideal)) best = i; });
        const id = c + ' ' + best;
        if (!shared.has(id)) shared.set(id, []);
        const crossing = { c, gap: gaps[c][best], ideal, y: gaps[c][best].y };
        shared.get(id).push(crossing);
        return crossing;
      });
    }
    // Crossings that share a gap are spread across it; under a column's
    // last node they stack downwards, where there is room.
    for (const list of shared.values()) {
      if (list.length < 2) continue;
      list.sort((a, b) => a.ideal - b.ideal);
      const room = list[0].gap.room;
      if (Number.isFinite(room)) {
        const step = Math.min(STEP, Math.max(0, room - 6) / (list.length - 1));
        list.forEach((crossing, j) => { crossing.y = list[0].gap.y + (j - (list.length - 1) / 2) * step; });
      } else {
        list.forEach((crossing, j) => { crossing.y = list[0].gap.y + j * (STEP + 1); });
      }
    }

    // The lanes of each gutter, each with the heights where it meets the
    // gutter's left side and its right.
    const lanes = columns.map(() => new Map());
    const lane = (g, key) => {
      if (!lanes[g].has(key)) lanes[g].set(key, { key, lefts: [], rights: [], ys: [] });
      return lanes[g].get(key);
    };
    const meet = (l, side, y) => { (side === 'left' ? l.lefts : l.rights).push(y); l.ys.push(y); };
    for (const plan of plans) {
      const last = plan.gutters.length - 1;
      plan.gutters.forEach(({ g, key }, j) => {
        const l = lane(g, key);
        const from = j === 0 ? portOf(plan, 'out') : plan.at[j - 1].y;
        const to = j === last ? portOf(plan, 'in') : plan.at[j].y;
        if (plan.exit === plan.enter) { meet(l, 'left', from); meet(l, 'left', to); }
        else if (plan.exit === 'right') { meet(l, 'left', from); meet(l, 'right', to); }
        else { meet(l, 'right', from); meet(l, 'left', to); }
      });
    }

    // Lanes ordered across each gutter to cross each other least, then
    // packed: lanes that never run beside each other share a track.
    const x = new Map();
    lanes.forEach((map, g) => {
      const list = [...map.values()].sort((a, b) => {
        const ma = a.ys.reduce((s, y) => s + y, 0) / a.ys.length;
        const mb = b.ys.reduce((s, y) => s + y, 0) / b.ys.length;
        return ma - mb || (a.key < b.key ? -1 : 1);
      });
      list.forEach((l) => { l.span = span(l); });
      // Crossings with `a` placed to the right of `b`.
      const cost = (a, b) => a.lefts.filter((y) => inside(y, b.span)).length + b.rights.filter((y) => inside(y, a.span)).length;
      for (let pass = 0; pass < list.length; pass++) {
        let swapped = false;
        for (let i = 0; i + 1 < list.length; i++) {
          const a = list[i];
          const b = list[i + 1];
          if (cost(a, b) < cost(b, a)) { list[i] = b; list[i + 1] = a; swapped = true; }
        }
        if (!swapped) break;
      }
      const track = new Map();
      let tracks = 0;
      list.forEach((l, i) => {
        let t = 0;
        for (let j = 0; j < i; j++) if (overlaps(list[j].span, l.span)) t = Math.max(t, track.get(list[j].key) + 1);
        track.set(l.key, t);
        tracks = Math.max(tracks, t + 1);
      });
      const [g0, g1] = gutter(g);
      const lo = g0 + MARGIN;
      const hi = Math.max(lo, g1 - MARGIN);
      const step = tracks > 1 ? Math.min(SPACING, (hi - lo) / (tracks - 1)) : 0;
      const start = (lo + hi) / 2 - (step * (tracks - 1)) / 2;
      for (const l of list) x.set(g + ' ' + l.key, start + track.get(l.key) * step);
    });
    const xOf = (g, key) => x.get(g + ' ' + key);

    // Ports spread down each side, nested so the lines that meet a node
    // don't cross just before it.
    const sides = new Map();
    const attach = (node, side, id, laneX, toward) => {
      const k = node.key + ' ' + side;
      if (!sides.has(k)) sides.set(k, { node, side, list: [] });
      const list = sides.get(k).list;
      if (!list.some((a) => a.id === id)) list.push({ id, laneX, toward });
    };
    for (const plan of plans) {
      const first = plan.gutters[0];
      const last = plan.gutters[plan.gutters.length - 1];
      const firstTo = plan.gutters.length > 1 ? plan.at[0].y : portOf(plan, 'in');
      const lastFrom = plan.gutters.length > 1 ? plan.at[plan.at.length - 1].y : portOf(plan, 'out');
      attach(plan.u, plan.exit, plan.u.key + ' ' + plan.exit + ' ' + first.key, xOf(first.g, first.key), firstTo);
      attach(plan.v, plan.enter, plan.v.key + ' ' + plan.enter + ' in ' + plan.e.id, xOf(last.g, last.key), lastFrom);
    }
    for (const { node, side, list } of sides.values()) {
      const m = mid(node);
      const far = (a) => (side === 'left' ? -a.laneX : a.laneX);
      const group = (a) => (a.toward < m - 1 ? 0 : a.toward > m + 1 ? 2 : 1);
      list.sort((a, b) => group(a) - group(b)
        || (group(a) === 0 ? far(a) - far(b) : group(a) === 2 ? far(b) - far(a) : 0)
        || a.toward - b.toward || (a.id < b.id ? -1 : 1));
      const room = node.y1 - node.y0 - 2 * INSET;
      const step = list.length > 1 ? Math.max(0, Math.min(PORT, room / (list.length - 1))) : 0;
      list.forEach((a, i) => port.set(a.id, m + (i - (list.length - 1) / 2) * step));
    }

    // Each edge's corners.
    const out = new Map();
    for (const plan of plans) {
      const { u, v } = plan;
      const yOut = portOf(plan, 'out');
      const yIn = portOf(plan, 'in');
      const pts = [[plan.exit === 'right' ? u.x1 : u.x0, yOut]];
      plan.gutters.forEach(({ g, key }, j) => {
        const lx = xOf(g, key);
        pts.push([lx, j === 0 ? yOut : plan.at[j - 1].y]);
        if (j < plan.at.length) pts.push([lx, plan.at[j].y]);
      });
      const lx = xOf(plan.gutters[plan.gutters.length - 1].g, plan.gutters[plan.gutters.length - 1].key);
      pts.push([lx, yIn], [plan.enter === 'left' ? v.x0 : v.x1, yIn]);
      out.set(plan.e.id, { points: tidy(pts), enter: plan.enter });
    }
    return out;
  }

  // Corners only: repeated points and points along a straight run go.
  function tidy(pts) {
    const out = [];
    for (const p of pts) {
      const q = out[out.length - 1];
      if (q && Math.abs(q[0] - p[0]) < 0.01 && Math.abs(q[1] - p[1]) < 0.01) continue;
      out.push(p);
    }
    for (let i = out.length - 2; i > 0; i--) {
      const [a, b, c] = [out[i - 1], out[i], out[i + 1]];
      if ((Math.abs(a[0] - b[0]) < 0.01 && Math.abs(b[0] - c[0]) < 0.01) || (Math.abs(a[1] - b[1]) < 0.01 && Math.abs(b[1] - c[1]) < 0.01)) out.splice(i, 1);
    }
    return out;
  }

  // An SVG path through the corners, each rounded.
  function path(points, radius) {
    const r2 = (n) => Math.round(n * 100) / 100;
    let d = 'M' + r2(points[0][0]) + ' ' + r2(points[0][1]);
    for (let i = 1; i < points.length - 1; i++) {
      const [a, b, c] = [points[i - 1], points[i], points[i + 1]];
      const lin = Math.hypot(b[0] - a[0], b[1] - a[1]);
      const lout = Math.hypot(c[0] - b[0], c[1] - b[1]);
      const r = Math.min(radius, lin / 2, lout / 2);
      const p = [b[0] - ((b[0] - a[0]) / lin) * r, b[1] - ((b[1] - a[1]) / lin) * r];
      const q = [b[0] + ((c[0] - b[0]) / lout) * r, b[1] + ((c[1] - b[1]) / lout) * r];
      d += ' L' + r2(p[0]) + ' ' + r2(p[1]) + ' Q' + r2(b[0]) + ' ' + r2(b[1]) + ' ' + r2(q[0]) + ' ' + r2(q[1]);
    }
    const end = points[points.length - 1];
    return d + ' L' + r2(end[0]) + ' ' + r2(end[1]);
  }

  return { lay, path };
})();
