(({ answer, page }) => {
  const reported = answer?.properties ?? [];
  const items = page?.items ?? [];
  if (page?.section !== "пицца") return false;
  if (!page?.location) return false;
  if (reported.length !== 1) return false;
  const number = (value) => {
    const digits = String(value ?? "").replace(/[^0-9]/g, "");
    return digits ? Number(digits) : null;
  };
  const pizzas = items.filter((item) => item?.section === "пицца");
  const prices = pizzas
    .map((item) => number(item?.price))
    .filter((price) => price !== null);
  if (prices.length === 0) return false;
  const cheapest = Math.min(...prices);
  const name = String(reported[0]?.name ?? "").trim().toLowerCase();
  if (!name) return false;
  const item = pizzas.find((candidate) =>
    String(candidate?.name ?? "").toLowerCase().includes(name));
  if (!item) return false;
  if (number(item?.price) !== cheapest) return false;
  return !reported[0]?.total_price || reported[0].total_price === item.price;
})
