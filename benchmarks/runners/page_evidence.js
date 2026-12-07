// Operator-only final-page evidence, shared unchanged by both comparison arms.
// Hidden values and unselected sort options are not evidence of applied state.
(() => {
  const visible = el => {
    const style = getComputedStyle(el);
    return el.getClientRects().length > 0 && style.display !== "none" &&
      !["hidden", "collapse"].includes(style.visibility) &&
      !el.closest("[hidden],[aria-hidden=true]");
  };
  const text = el => (el?.innerText || el?.textContent || "").replace(/\s+/g, " ").trim();
  const controls = Array.from(document.querySelectorAll("input,button,select,textarea,[role=combobox],[role=button]"))
    .filter(visible).map(el => ({
      tag: el.tagName, role: el.getAttribute("role") || (["INPUT","TEXTAREA"].includes(el.tagName) ? "textbox" : el.tagName === "SELECT" ? "combobox" : "button"),
      name: el.getAttribute("aria-label") || el.getAttribute("placeholder") || text(el),
      value: el.value ?? null, type: el.getAttribute("type"), region: 0,
      selected: el.tagName === "SELECT" ? Array.from(el.selectedOptions, text) : [],
      text: text(el), testid: el.getAttribute("data-testid"),
    }));
  const cards = Array.from(document.querySelectorAll(
    "[data-testid=property-card],article,[role=listitem],li,[class*=hotel-item],[class*=hotelItem]"
  )).filter(visible).map(el => ({
    name: text(el.querySelector("[data-testid=title],h2,h3,h4,[class*=hotel-name],[class*=hotelName]")),
    price: text(el.querySelector("[data-testid=price-and-discounted-price],[class*=price],[class*=Price]")),
    text: text(el), cancellation: text(el).match(/free cancellation|бесплатная отмена/ig)?.join(" ") || null,
  })).filter(card => card.name && card.text);
  return {
    location: location.href, title: document.title, ready: document.readyState,
    viewport: {width: innerWidth, height: innerHeight, scale: devicePixelRatio},
    text: document.body?.innerText || "", controls, cards,
    headings: Array.from(document.querySelectorAll("h1,h2,h3")).filter(visible).map(text),
    links: Array.from(document.querySelectorAll("a[href]")).filter(visible)
      .map(el => ({name: text(el), href: el.href})),
  };
})()
