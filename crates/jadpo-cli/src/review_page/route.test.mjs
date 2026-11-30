// How the review page's flow chart lays its lines (area 17, "The web
// view"; chunk U1): in the gutters between its columns and through the
// gaps between its nodes, so no line passes over a node it doesn't join.
// The page's script carries route.js as it is here, which the Rust tests
// check, so this is what ships.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import vm from 'node:vm';

const read = (name) => readFileSync(new URL(name, import.meta.url), 'utf8');
const Route = vm.runInNewContext(read('./route.js') + '\nRoute');

// A chart with `counts[c]` nodes in column c, set out as the page sets
// them: a narrow callers' column, wide others, 60px gutters.
function chart(counts, height = () => 50) {
  const widths = [112, 180, 180, 180];
  let x = 16;
  const columns = counts.map((n, c) => {
    const x0 = x;
    const x1 = x + widths[c % widths.length];
    x = x1 + 60;
    let y = 40;
    const nodes = [];
    for (let i = 0; i < n; i++) {
      const h = height(c, i);
      nodes.push({ key: c + ':' + i, x0, y0: y, x1, y1: y + h });
      y += h + 14;
    }
    return { nodes };
  });
  return { columns, width: x - 60 + 28 };
}

// Whether the segment from p to q runs through the inside of box b.
function through(p, q, b) {
  const x0 = Math.min(p[0], q[0]);
  const x1 = Math.max(p[0], q[0]);
  const y0 = Math.min(p[1], q[1]);
  const y1 = Math.max(p[1], q[1]);
  return x1 > b.x0 + 0.5 && x0 < b.x1 - 0.5 && y1 > b.y0 + 0.5 && y0 < b.y1 - 0.5;
}

// Lays the lines and checks what every line must do: run straight across
// and down only, pass over no node, start on a side of the node it leaves
// and end on a side of the node it enters.
function laid({ columns, width }, edges) {
  const routes = Route.lay(columns, edges, width);
  const boxes = columns.flatMap((col) => col.nodes);
  const byKey = new Map(boxes.map((b) => [b.key, b]));
  for (const e of edges) {
    const route = routes.get(e.id);
    assert.ok(route, 'a line for ' + e.id);
    const pts = route.points;
    for (let i = 0; i + 1 < pts.length; i++) {
      const [p, q] = [pts[i], pts[i + 1]];
      assert.ok(Math.abs(p[0] - q[0]) < 0.01 || Math.abs(p[1] - q[1]) < 0.01, e.id + ' runs only across and down');
      for (const b of boxes) assert.ok(!through(p, q, b), e.id + ' passes over ' + b.key);
    }
    const u = byKey.get(e.from);
    const v = byKey.get(e.to);
    const [s, t] = [pts[0], pts[pts.length - 1]];
    assert.ok((s[0] === u.x0 || s[0] === u.x1) && s[1] > u.y0 && s[1] < u.y1, e.id + ' leaves from a side of ' + e.from);
    assert.ok((t[0] === v.x0 || t[0] === v.x1) && t[1] > v.y0 && t[1] < v.y1, e.id + ' enters a side of ' + e.to);
  }
  return routes;
}

const edge = (from, to) => ({ id: from + '>' + to, from, to });

test('a line between neighbouring columns runs down the gutter between them', () => {
  const c = chart([2, 3]);
  const routes = laid(c, [edge('0:0', '1:2'), edge('0:1', '1:0')]);
  for (const { points } of routes.values()) {
    const down = points.filter((p, i) => i && Math.abs(points[i - 1][0] - p[0]) < 0.01);
    for (const p of down) assert.ok(p[0] > 128 && p[0] < 188, 'in the gutter');
    assert.equal(routes.get('0:0>1:2').enter, 'left');
  }
});

test('a line that skips a column goes through a gap in it, never over a node', () => {
  const c = chart([1, 4, 4, 4]);
  laid(c, [edge('1:0', '3:3'), edge('1:3', '3:0'), edge('1:1', '3:1'), edge('0:0', '3:2')]);
});

test('a call within a column turns in the gutter to its right and comes back in from the right', () => {
  const c = chart([1, 2, 5, 2]);
  const routes = laid(c, [edge('2:0', '2:3'), edge('2:4', '2:1'), edge('2:1', '2:2'), edge('3:0', '3:1')]);
  assert.equal(routes.get('2:0>2:3').enter, 'right');
  const ends = routes.get('3:0>3:1').points;
  assert.ok(Math.max(...ends.map((p) => p[0])) <= c.width, 'the last column’s calls stay inside the chart');
});

test('a line back to an earlier column comes in from the right', () => {
  const c = chart([1, 3, 3, 3]);
  const routes = laid(c, [edge('3:2', '1:0'), edge('2:0', '1:2')]);
  assert.equal(routes.get('3:2>1:0').enter, 'right');
});

test('lines into one node meet it at different heights', () => {
  const c = chart([2, 4, 1]);
  const edges = [edge('1:0', '2:0'), edge('1:1', '2:0'), edge('1:2', '2:0'), edge('1:3', '2:0'), edge('0:0', '2:0')];
  const routes = laid(c, edges);
  const heights = edges.map((e) => { const p = routes.get(e.id).points; return p[p.length - 1][1]; });
  assert.equal(new Set(heights).size, heights.length, 'each line meets the node at its own height');
});

test('every line runs down a gutter, never down a column', () => {
  const c = chart([2, 5, 6, 4]);
  const edges = [edge('0:0', '1:4'), edge('0:1', '2:5'), edge('1:0', '3:3'), edge('2:2', '2:5'), edge('3:3', '1:1'), edge('1:4', '2:0')];
  const routes = laid(c, edges);
  const spans = c.columns.map((col) => [col.nodes[0].x0, col.nodes[0].x1]);
  for (const { points } of routes.values()) {
    for (let i = 1; i < points.length; i++) {
      if (Math.abs(points[i - 1][0] - points[i][0]) > 0.01) continue;
      const x = points[i][0];
      assert.ok(spans.every(([a, b]) => x <= a || x >= b), 'a run down at ' + x + ' is in a gutter');
    }
  }
});

test('charts of every shape: no line passes over a node', () => {
  let seed = 7;
  const random = () => { seed = (seed * 1103515245 + 12345) % 2147483648; return seed / 2147483648; };
  for (let round = 0; round < 300; round++) {
    const columns = 2 + Math.floor(random() * 3);
    const counts = Array.from({ length: columns }, () => 1 + Math.floor(random() * 9));
    const c = chart(counts, () => 38 + Math.floor(random() * 40));
    const keys = c.columns.flatMap((col) => col.nodes.map((n) => n.key));
    const edges = new Map();
    const many = Math.floor(random() * keys.length * 2);
    for (let i = 0; i < many; i++) {
      const from = keys[Math.floor(random() * keys.length)];
      const to = keys[Math.floor(random() * keys.length)];
      if (from !== to) edges.set(from + '>' + to, edge(from, to));
    }
    laid(c, [...edges.values()]);
  }
});

test('the same chart lays the same lines', () => {
  const c = chart([2, 4, 5, 3]);
  const edges = [edge('0:0', '1:1'), edge('1:1', '2:4'), edge('1:0', '3:2'), edge('2:1', '2:3'), edge('2:4', '3:0')];
  const once = [...Route.lay(c.columns, edges, c.width)];
  const again = [...Route.lay(c.columns, edges, c.width)];
  assert.deepEqual(JSON.parse(JSON.stringify(once)), JSON.parse(JSON.stringify(again)));
});

test('a path rounds its corners and ends where the line does', () => {
  const d = Route.path([[0, 0], [20, 0], [20, 30], [40, 30]], 6);
  assert.equal(d, 'M0 0 L14 0 Q20 0 20 6 L20 24 Q20 30 26 30 L40 30');
  assert.equal(Route.path([[0, 5], [30, 5]], 6), 'M0 5 L30 5');
});
