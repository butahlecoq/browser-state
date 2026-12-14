// Isolated-world diagnostic only. Never dispatch at sampled points.
(() => {
  const selector = 'a[href],button,input,textarea,select,[role=button]';
  const fractions = [.1, .25, .5, .75, .9];
  const five = [12, 6, 8, 16, 18];
  const viewport = window.visualViewport;
  const left = viewport?.offsetLeft ?? 0, top = viewport?.offsetTop ?? 0;
  const right = Math.min(document.documentElement.clientWidth, left + (viewport?.width ?? innerWidth));
  const bottom = Math.min(innerHeight, top + (viewport?.height ?? innerHeight));

  function sample(n) {
    if (!n.isConnected) return {kind: 'detached'};
    const style = getComputedStyle(n);
    if (document.hidden || style.visibility !== 'visible' || style.pointerEvents === 'none'
        || n.matches(':disabled')) return {kind: 'excluded'};
    let best, area = 0;
    for (const rect of n.getClientRects()) {
      const x = Math.max(left, rect.left), y = Math.max(top, rect.top);
      const w = Math.min(right, rect.right) - x, h = Math.min(bottom, rect.bottom) - y;
      if (w >= 1 && h >= 1 && w*h > area) {
        best = {x, y, w, h};
        area = w*h;
      }
    }
    if (!best) return {kind: 'noBox'};
    const {x, y, w, h} = best;
    const hits = [], nested = [], blockers = new Set();
    for (const fy of fractions) for (const fx of fractions) {
      const hit = document.elementFromPoint(x + w*fx, y + h*fy);
      const inside = n.contains(hit);
      hits.push(inside);
      nested.push(inside && hit.closest(selector) !== n);
      if (!inside) blockers.add(hit);
    }
    const index = five.find(i => hits[i]);
    const kind = index === 12 ? 'center' : index !== undefined ? 'quadrant'
      : hits.some(Boolean) ? 'extra' : 'miss';
    return {kind, best, hits, nested, blockers: blockers.size,
            nestedFirst: index !== undefined && nested[index]};
  }

  const initial = !globalThis.gridNodes;
  if (initial) {
    const nodes = globalThis.crashTarget ? [globalThis.crashTarget]
      : [...document.querySelectorAll(selector)].slice(0, 512);
    globalThis.gridNodes = nodes.map(n => ({n, first: sample(n)}));
  }
  const result = {initial, total: gridNodes.length};
  const count = key => result[key] = (result[key] || 0) + 1;
  for (const item of gridNodes) {
    const {n, first} = item;
    const now = initial ? first : sample(n);
    item.first = now;
    count(now.kind);
    if (now.nestedFirst) count('nestedFirst');
    if (globalThis.crashTarget) {
      result.points = now.hits?.filter(Boolean).length;
      result.blockers = now.blockers;
    }
    if (initial || first.kind !== 'extra') continue;
    count('then_' + now.kind);
    if (now.kind === 'extra' && JSON.stringify(first.best) === JSON.stringify(now.best)
        && first.hits.some((hit, i) => hit && now.hits[i] && !first.nested[i] && !now.nested[i]))
      count('retainedExtra');
  }
  return result;
})()
