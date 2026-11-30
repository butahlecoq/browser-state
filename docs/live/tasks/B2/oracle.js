(({ answer, page }) => {
  const properties = answer?.properties ?? [];
  const cards = page?.cards ?? [];
  if (properties.length < 3) return false;
  if (!page?.location || !page?.dates?.check_in || !page?.dates?.check_out) return false;
  if (page?.guests !== 2) return false;
  return properties.slice(0, 3).every((property) => {
    const name = String(property?.name ?? "").trim().toLowerCase();
    if (!name) return false;
    const card = cards.find((candidate) =>
      String(candidate?.name ?? "").toLowerCase().includes(name));
    if (!card) return false;
    const labels = String(card?.cancellation ?? "").toLowerCase();
    if (!labels.includes("free cancellation")) return false;
    return !property?.total_price || !card?.price || property.total_price === card.price;
  });
})
