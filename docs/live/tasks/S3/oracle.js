(({ answer, page }) => {
  const reported = answer?.properties ?? [];
  const items = page?.items ?? [];
  if (page?.section !== "салаты") return false;
  if (!page?.location) return false;
  if (reported.length < 3) return false;
  const number = (value) => {
    const digits = String(value ?? "").replace(/[^0-9]/g, "");
    return digits ? Number(digits) : null;
  };
  return reported.slice(0, 3).every((property) => {
    const name = String(property?.name ?? "").trim().toLowerCase();
    if (!name) return false;
    const item = items.find(
      (candidate) =>
        candidate?.section === "салаты" &&
        String(candidate?.name ?? "").toLowerCase().includes(name),
    );
    if (!item) return false;
    const price = number(item?.price);
    if (price === null || price > 260) return false;
    return !property?.total_price || property.total_price === item.price;
  });
})
