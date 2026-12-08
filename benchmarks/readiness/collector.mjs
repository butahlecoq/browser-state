export const LIMITS = Object.freeze({
  nodes: Number(process.env.READINESS_NODES || 50_000),
  bytes: Number(process.env.READINESS_BYTES || 8_000_000),
  scanMs: Number(process.env.READINESS_SCAN_MS || 40),
  messageBytes: 32_000_000, eventBytes: 32_000_000, events: 30_000,
});
export const ATTRS = Object.freeze([
  'alt', 'aria-busy', 'aria-checked', 'aria-disabled', 'aria-expanded',
  'aria-hidden', 'aria-label', 'aria-labelledby', 'aria-selected', 'class',
  'checked', 'disabled', 'for', 'hidden', 'href', 'id', 'inert', 'multiple', 'name',
  'readonly', 'role', 'selected', 'style', 'title', 'type', 'value',
]);

export function collectorSource(guard) {
  return `(${install.toString()})(${JSON.stringify({ guard, limits: LIMITS, attrs: ATTRS })})`;
}

function install({ guard, limits, attrs }) {
  const allowed = new Set(attrs);
  let activity = 0, material = 0, prior = null, stickyBusy = false;
  const observer = guard ? new MutationObserver(records => consume(records)) : null;
  function consume(records) {
    if (!records.length) return;
    activity += records.length;
    for (const r of records) {
      if (r.type === 'attributes' && r.attributeName === 'aria-busy' &&
          (r.oldValue === 'true' || r.target.getAttribute('aria-busy') === 'true')) {
        stickyBusy = true;
      }
    }
  }
  if (observer) observer.observe(document, {
    subtree: true, childList: true, characterData: true,
    attributes: true, attributeOldValue: true, attributeFilter: attrs,
  });
  const generation = crypto.randomUUID();
  function scan(full = false) {
    const begun = performance.now(), common = [], native = [];
    let bytes = 0, busy = stickyBusy, gap = null;
    stickyBusy = false;
    if (observer) consume(observer.takeRecords());
    busy ||= stickyBusy;
    stickyBusy = false;
    const stack = [[document, -1, false]];
    while (stack.length) {
      if (common.length >= limits.nodes || bytes > limits.bytes ||
          performance.now() - begun > limits.scanMs) { gap = 'scan-budget'; break; }
      const [node, parent, excludedText] = stack.pop();
      const index = common.length, element = node.nodeType === 1;
      const skipText = excludedText || (element && ['SCRIPT', 'STYLE'].includes(node.nodeName));
      const attributes = element ? [...node.attributes]
        .filter(a => allowed.has(a.name)).map(a => [a.name, a.value])
        .sort((a, b) => a[0].localeCompare(b[0])) : [];
      const row = [parent, node.nodeType, node.nodeName,
        node.nodeType === 3 && !skipText ? node.nodeValue : '', attributes];
      common.push(row);
      bytes += JSON.stringify(row).length * 2;
      if (element) {
        busy ||= node.getAttribute('aria-busy') === 'true';
        if (node.localName === 'iframe' || node.localName === 'frame') gap = 'frames-unimplemented';
        if (node.shadowRoot) gap = 'open-shadow-unimplemented';
        const style = getComputedStyle(node);
        const properties = {};
        for (const key of ['value', 'checked', 'disabled', 'selected', 'readOnly', 'inert']) {
          if (key in node && ['string', 'boolean'].includes(typeof node[key])) properties[key] = node[key];
        }
        native.push([index, properties, {
          display: style.display, visibility: style.visibility,
          contentVisibility: style.contentVisibility,
          hidden: !node.checkVisibility({ checkOpacity: false, checkVisibilityCSS: true,
            contentVisibilityAuto: true }),
        }]);
      }
      for (let child = node.lastChild; child; child = child.previousSibling) {
        if (stack.length + common.length >= limits.nodes ||
            performance.now() - begun > limits.scanMs) { gap = 'scan-budget'; break; }
        stack.push([child, index, skipText]);
      }
    }
    const exact = JSON.stringify([common, native]);
    bytes += JSON.stringify(native).length * 2;
    if (bytes > limits.bytes) gap = 'material-byte-budget';
    if (!Number.isSafeInteger(activity + 1) || !Number.isSafeInteger(material + 1)) gap = 'counter-overflow';
    if (prior !== exact) { material++; prior = exact; }
    const result = { generation, activity, material, busy, gap, nodes: common.length,
      bytes, scanMs: performance.now() - begun, url: location.href };
    if (full) Object.assign(result, { common, native });
    return result;
  }
  globalThis.__readiness = { scan };
  return { generation };
}

export function snapshotCommon(snapshot) {
  if (snapshot.documents.length !== 1) throw new Error('coverage-unavailable/snapshot-frame-coverage');
  const { nodes } = snapshot.documents[0], strings = snapshot.strings;
  const string = index => index === -1 ? '' : strings[index];
  if (nodes.shadowRootType?.index?.length) throw new Error('coverage-unavailable/snapshot-shadow-coverage');
  if (nodes.nodeType.length > LIMITS.nodes) throw new Error('coverage-unavailable/snapshot-node-budget');
  const skip = [];
  return nodes.nodeType.map((type, i) => {
    const name = string(nodes.nodeName[i]);
    const parent = nodes.parentIndex[i];
    skip[i] = skip[parent] || ['SCRIPT', 'STYLE'].includes(name);
    const attributes = [];
    for (let k = 0; k < (nodes.attributes[i]?.length ?? 0); k += 2) {
      const key = string(nodes.attributes[i][k]);
      if (ATTRS.includes(key)) attributes.push([key, string(nodes.attributes[i][k + 1])]);
    }
    attributes.sort((a, b) => a[0].localeCompare(b[0]));
    return [parent, type, name, type === 3 && !skip[i] ? string(nodes.nodeValue[i]) : '', attributes];
  });
}
