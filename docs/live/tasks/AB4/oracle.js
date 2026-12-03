(({ answer }) => {
  const raw = typeof answer === "string" ? answer : JSON.stringify(answer ?? "");
  const value = raw.toLowerCase().replace(/[^a-z0-9]+/g, " ").trim();
  const groups = [
    ["wanda austin"],
    ["ronald d sugar", "ron sugar"],
    ["sue wagner"]
  ];
  return groups.every((aliases) => aliases.some((name) => value.includes(name)));
})
