(({ answer }) => {
  const raw = typeof answer === "string" ? answer : JSON.stringify(answer ?? "");
  const match = raw.replace(/,/g, ".").match(/-?\d+(?:\.\d+)?/);
  if (!match) return false;
  const value = Number(match[0]);
  return Math.abs(value - 14.2) <= 0.2;
})
