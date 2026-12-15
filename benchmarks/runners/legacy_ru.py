"""RU legacy-web operator probe. No book text is written to the report."""
import json

from identity_frames import browser, resolve

ROOT = "https://lib.ru/"
STEPS = [
    ("РУССКАЯ КЛАССИКА", "LITRA/"),
    ("Пушкин Александр Сергеевич", "LITRA/PUSHKIN/"),
    ("Капитанская дочка", "LITRA/PUSHKIN/kapitan.txt"),
    ("Александр Сергеевич Пушкин. Капитанская дочка", "LITRA/PUSHKIN/"),
    ("Дубровский", "LITRA/PUSHKIN/dubrowskij.txt"),
]


def run(cli=None):
    log = {"arm": "browse" if cli else "state", "steps": []}
    with browser(cli, ROOT) as driver:
        if driver.url != ROOT:
            return {**log, "redirect": True}
        for label, path in STEPS:
            address = resolve(driver, label, "link", "click")
            step = {"source": address[2] if address else "missing"}
            log["steps"].append(step)
            if not address:
                break
            try:
                step["receipt"] = driver.click(address[0])
            except RuntimeError as error:
                step["error"] = type(error).__name__
                break
            step["arrived"] = driver.evaluate("location.href===" + json.dumps(ROOT + path))
            if not step["arrived"] or step["receipt"] not in (True, "acknowledged"):
                break
            step["encoding"] = driver.evaluate("document.characterSet")
            if path.endswith("kapitan.txt"):
                heading = driver.evaluate(
                    r"document.body.innerText.match(/ГЛАВА\s+I\.\s+([^\n.]{1,70})\./)?.[1] || ''")
                step["heading_read"] = bool(heading.strip())
    return log


if __name__ == "__main__":
    print(json.dumps(run()))
