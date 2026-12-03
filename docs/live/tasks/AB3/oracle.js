(({ answer }) => {
  const raw = typeof answer === "string" ? answer : JSON.stringify(answer ?? "");
  const value = raw.toLowerCase().replace(/\s+/g, "");
  return value.includes("release-101") &&
    value.includes("delphinapterus_leucas.asm228892v3.101.gff3.gz");
})
