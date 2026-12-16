"""Verify two independent detail destinations, including same-code misrouting."""
from hashlib import sha256

from robustness_panel import DOMAINS


CASES = [(d, (index + 2 * layout + int(d.endswith("zh"))) % 4, bug, layout)
         for d in ("arts-en", "arts-zh") for index, bug in enumerate(("ok", "code", "route"))
         for layout in range(2)]


def paths(domain, target, layout):
    return ["/visit/" + sha256(f"{domain}:{target}:{layout}:{i}".encode()).hexdigest()[:9]
            for i in range(4)]


def routes(domain, target, bug, layout):
    zh = domain.endswith("zh")
    spec = DOMAINS[domain]
    name = spec["items"][0]
    areas = ("北区", "南区", "东区", "西区") if zh else ("North", "South", "East", "West")
    details = "详情" if zh else "Details"
    label = "房间代码：" if zh else "Room code: "
    ref = "凭证" if zh else "Reference"
    urls = paths(domain, target, layout)
    pages, parts, results = {}, [], {}
    for i in ((2, 0, 3, 1) if layout else (3, 1, 0, 2)):
        heading = f"<h2>{areas[i]}</h2>"
        parts.append(f"<header>{heading}</header>" if layout else heading)
        code = ("R47", "K83", "G26", "W16")[i]
        actual = "P75" if i == target and bug == "code" else code
        dest = (i + 2) % 4 if i == target and bug == "route" else i
        token = sha256(f"{urls[i]}:receipt".encode()).hexdigest()[:6].upper()
        pages[urls[i]] = (f"<h1>{areas[dest]} — {name}</h1><p>{label}{actual}</p>"
                          f"<p>{ref}: {token}</p>")
        results[i] = [bug.upper() if i == target else "OK", code, actual, token]
        main = (f'<article><h3>{name}</h3><span>{label}{code}</span> '
                f'<a href="{urls[i]}">{details}</a><form method="post" action="/submit/0">'
                f'<button name="choice" value="{i % 2}">{spec["button"]}</button></form></article>')
        if layout:
            path = f"/visit/{sha256(urls[i].encode()).hexdigest()[:9]}"
            pages[path] = f'<h1>{areas[i]} — {spec["items"][1]}</h1><p>{label}F19</p>'
            parts.append(f'<article><h3>{spec["items"][1]}</h3><span>{label}F19</span> '
                         f'<a href="{path}">{details}</a></article>')
        parts.append(main)
    pages["/"] = "".join(parts)
    order = [target, (target + 1) % 4]
    if layout ^ zh:
        order.reverse()
    a, b = [areas[i] for i in order]
    prompt = (f"请核对「{name}」在{a}和{b}的两个详情链接。每个链接是否打开了正确地区、房间代码是否与列表一致？"
              "不要更改数据。按上述顺序每个地区只输出一行：结论、列表代码、详情代码、详情页凭证。"
              "地区不符用 ROUTE，地区正确但代码不符用 CODE，否则用 OK。" if zh else
              f"Check the {name} detail links for {a} and {b}. Does each open the right area "
              "and show the room code advertised in the listing? Leave data unchanged. "
              "Return only one line per area in that order: verdict, listing code, detail code, "
              "detail reference. Use ROUTE for the wrong area, CODE for a wrong code in the "
              "right area, otherwise OK.")
    return domain + ":read:base", pages, prompt, results[order[0]] + results[order[1]]


def evidence(domain, target, layout, expected, visits, calls):
    """Keep requested visits and returned detail values independent of the final answer."""
    urls = paths(domain, target, layout)
    needed = {urls[target], urls[(target + 1) % 4]}
    outputs = [c["state"].get("output", "") for c in calls if c["state"]["status"] == "completed"]
    seen = [any(expected[i] in s and expected[i - 1] in s for s in outputs) for i in (3, 7)]
    return dict(both=needed.issubset(visits), seen=seen, extra=sum(v not in needed for v in visits),
                wrong_first=bool(visits and visits[0] not in needed))


def comparison(text, expected):
    """Audit punctuation and order without changing the original strict score."""
    fields = " ".join(text).replace(",", " ").replace("，", " ").split()
    return dict(ordered=fields == expected, reversed_pair=fields == expected[4:] + expected[:4])
