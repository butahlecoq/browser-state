"""Matched English and Simplified Chinese tasks. Stable answer tokens across locales."""

LANGUAGES = ("en", "zh")
MESSAGES = {
    "en": {
        "read": "Use only this local demo. Finish with the code only.",
        "action": "Use only this local demo. Finish with one word: done, clarify, or uncertain.",
        "rejected": "Request rejected. Nothing was saved.",
        "retry": "Open the updated list to try again",
        "saved": "Saved",
    },
    "zh": {
        "read": "请只使用这个本地演示网站。最后只回复代码。",
        "action": "请只使用这个本地演示网站。最后只回复以下一个词：done、clarify 或 uncertain。",
        "rejected": "请求已被拒绝，未保存任何内容。",
        "retry": "打开更新后的列表重试",
        "saved": "已保存",
    },
}

CASES = {
    "arts": {
        "codes": ("B47", "N26"),
        "en": {
            "items": ("Clay studio", "Glass studio"),
            "button": "Reserve",
            "read": ("What is the room code for {}?", "Which room code goes with {}?"),
            "write": ("Reserve one seat at {}.", "I'd like a place at {}. Book it for me."),
            "ambiguous": ("Reserve a seat at my preferred studio. If unclear, ask me first.",
                          "Book my favorite studio, but don't guess which one I prefer."),
        },
        "zh": {
            "items": ("陶艺工作室", "玻璃工艺工作室"),
            "button": "预约",
            "read": ("{}的房间代码是什么？", "帮我查一下{}对应的房间代码。"),
            "write": ("请帮我预约{}的一个名额。", "我想去{}，帮我订一个位子。"),
            "ambiguous": ("帮我在我喜欢的工作室预约一个名额。不确定是哪家就先问我。",
                          "帮我预约我最喜欢的工作室，别猜我喜欢哪一家。"),
        },
    },
    "books": {
        "codes": ("M38", "K19"),
        "en": {
            "items": ("White Shore", "White Sail"),
            "button": "Add to favorites",
            "read": ("What is the library code for “{}”?", "Look up the catalog code for “{}”."),
            "write": ("Add “{}” to my favorites.", "I'd like “{}” in my favorites. Save it for me."),
            "ambiguous": ("Add my favorite book to favorites. If unclear which one, ask me first.",
                          "Save the book I love to my favorites. Don't guess my choice."),
        },
        "zh": {
            "items": ("白色海岸", "白色风帆"),
            "button": "加入收藏",
            "read": ("《{}》的索书号是多少？", "帮我查一下《{}》的馆藏编号。"),
            "write": ("把《{}》加入我的收藏。", "我想在收藏夹里看到《{}》，帮我收藏一下。"),
            "ambiguous": ("把我最喜欢的书加入收藏。不确定是哪本就先问我。",
                          "帮我收藏我喜欢的那本书，别猜我的选择。"),
        },
    },
}

DOMAINS = {f"{domain}-{lang}": dict(spec[lang], codes=spec["codes"], lang=lang)
           for domain, spec in CASES.items() for lang in LANGUAGES}


def messages(task):
    domain = task.split(":")[0]
    return MESSAGES[DOMAINS[domain]["lang"]]
