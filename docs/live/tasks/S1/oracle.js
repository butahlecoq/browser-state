(({ answer, page }) => {
  const reported = answer?.properties ?? [];
  const items = page?.items ?? [];
  if (page?.section !== "рыба") return false;
  if (reported.length < 3) return false;
  if (!page?.location) return false;
  return reported.slice(0, 3).every((property) => {
    const name = String(property?.name ?? "").trim().toLowerCase();
    if (!name) return false;
    const item = items.find(
      (candidate) =>
        candidate?.section === "рыба" &&
        String(candidate?.name ?? "").toLowerCase().includes(name),
    );
    if (!item) return false;
    return !property?.total_price || !item?.price || property.total_price === item.price;
  });
})
