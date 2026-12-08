export function expression(fields) {
  return `(() => {
    const fields = ${JSON.stringify(fields)}, values = {}, excerpts = {};
    const styles = new Map();
    const style = element => {
      if (!styles.has(element)) styles.set(element, getComputedStyle(element));
      return styles.get(element);
    };
    const excluded = element => {
      const css = style(element);
      return ['SCRIPT', 'STYLE', 'TEMPLATE', 'NOSCRIPT'].includes(element.tagName) ||
        css.display === 'none' || Number(css.opacity) === 0 ||
        css.contentVisibility === 'hidden' ||
        (css.contentVisibility === 'auto' && !element.checkVisibility({ contentVisibilityAuto: true }));
    };
    const connected = element => {
      if (!element.isConnected) return false;
      for (let parent = element; parent; parent = parent.parentElement) {
        if (excluded(parent)) return false;
      }
      return true;
    };
    const renderedText = element => {
      if (!connected(element)) return '';
      const visit = node => {
        if (node.nodeType === Node.TEXT_NODE) {
          if (style(node.parentElement).visibility !== 'visible') return '';
          const range = document.createRange();
          range.selectNodeContents(node);
          return [...range.getClientRects()].some(rect => rect.width > 0 && rect.height > 0)
            ? node.data : '';
        }
        if (node.nodeType !== Node.ELEMENT_NODE || excluded(node)) return '';
        if (node.tagName === 'BR') return ' ';
        const text = [...node.childNodes].map(visit).join('');
        const display = style(node).display;
        return display === 'contents' || display.startsWith('inline') ? text : ' ' + text + ' ';
      };
      return visit(element).replace(/\\s+/g, ' ').trim();
    };
    for (const [key, spec] of Object.entries(fields)) {
      const found = [];
      for (const element of document.querySelectorAll(spec.selector)) {
        if (!connected(element)) continue;
        if (spec.attribute && !element.checkVisibility({
          checkOpacity: true, checkVisibilityCSS: true, contentVisibilityAuto: true
        })) continue;
        const text = spec.attribute ? element[spec.attribute] : renderedText(element);
        const match = String(text || '').match(new RegExp(spec.pattern));
        if (!match) continue;
        const selected = spec.value_selector ? element.querySelector(spec.value_selector) : null;
        if (spec.value_selector && !selected) continue;
        const value = spec.value_selector ? renderedText(selected) : match[1];
        if (value) found.push(value.trim());
        excerpts[key] = String(text).slice(0, 1200);
      }
      const unique = [...new Set(found)];
      values[key] = unique.length === 1 ? unique[0] : null;
    }
    return { location: location.href, values, excerpts,
      bodyPresent: !!document.body?.isConnected && document.body.childNodes.length > 0 };
  })()`;
}

export function judge(task, page) {
  if (!page || page.bodyPresent !== true || !page.location || !page.values ||
      !task.expected || !Object.keys(task.expected).length) return false;
  const clean = url => { const u = new URL(url); u.hash = ''; return u.href; };
  try {
    if (clean(page.location) !== clean(task.source)) return false;
  } catch { return false; }
  return Object.keys(page.values).length === Object.keys(task.expected).length &&
    Object.entries(task.expected).every(([key, value]) =>
      typeof value === 'string' && value.length > 0 && page.values[key] === value);
}

export function fixtureTask(origin, name) {
  return {
    id: name, source: `${origin}/${name}${name === 'route' ? '?route=next' : ''}`,
    fields: { answer: { selector: '#answer',
      ...(name === 'property' ? { attribute: 'value' } : {}), pattern: '^(correct)$' } },
    expected: { answer: 'correct' },
  };
}
