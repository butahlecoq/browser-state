(({ answer, page }) => {
  const properties = answer?.properties ?? [];
  const cards = page?.cards ?? [];
  if (properties.length < 3) return false;
  if (!page?.location || !page?.dates?.check_in || !page?.dates?.check_out) return false;
  if (page?.guests !== 2) return false;
  if (page?.sort !== "price_asc") return false;
  const amount = (value) => {
    const match = String(value ?? "").replace(/,/g, "").match(/([0-9]+(?:\.[0-9]+)?)/);
    return match ? Number(match[1]) : Number.NaN;
  };
  const sorted = cards
    .filter((card) => !Number.isNaN(amount(card?.price)))
    .sort((left, right) => amount(left.price) - amount(right.price))
    .slice(0, 3);
  if (sorted.length < 3) return false;
  return properties.slice(0, 3).every((property, index) => {
    const name = String(property?.name ?? "").trim().toLowerCase();
    const card = sorted[index];
    if (!name || !String(card?.name ?? "").toLowerCase().includes(name)) return false;
    return !property?.total_price || !card?.price || property.total_price === card.price;
  });
})
