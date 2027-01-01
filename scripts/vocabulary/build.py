#!/usr/bin/env python3
# SPDX-FileCopyrightText: 2026 Shihab Shaharia
# SPDX-License-Identifier: AGPL-3.0-only

"""Builds the app's vocabulary (crates/core/data) from the lists in this folder.

    scripts/vocabulary/build.py [REPORT.tsv]

Each list has one entry per line: `Spelling | category | sounds like, sounds like`. They were drafted with AI
research help in December 2026 and checked by hand; names of products are facts, the lists are this project's own.

The rules keep ordinary English safe:
- A spelling that is also an everyday English word ("Cursor", "Linear", "Robin") is left out: fixing it would capitalise
  the word everywhere. The 1934 dictionary on Macs lists many rare words ("hasan", "rana"), so the list below, checked by
  hand, decides which are everyday. Lowercase entries change nothing in text, so they stay.
- A "sounds like" form that is a real word or name is left out ("jason" for JSON). So are the phrases in DROP, which
  people say and mean ("read me" for README).
- Names and Desi words keep no multi-word forms.
With REPORT.tsv from the vocab_eval example, words the model only gets right with a hint go into hints.txt.
"""
import csv, os, re, subprocess, sys, tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
DATA = os.path.join(HERE, "..", "..", "crates", "core", "data")
LISTS = ["apps", "terms", "desi", "names"]

# Phrases people say and mean, or that would drop or change a word.
DROP = {
    "read me", "two pull", "i message", "i phone", "i work", "red is", "stand up", "roll back", "cherry pick",
    "mark down", "full story", "standard error", "standard in", "standard out", "change own", "year over year",
    "month over month", "quarter over quarter", "week over week", "quarter one", "quarter two", "quarter three",
    "quarter four", "fiscal year twenty six", "two factor", "end to end", "one on one", "one to one", "use state",
    "use effect", "use ref", "use memo", "gemma model", "mistral ai", "perplexity ai", "gemini ai", "visual studio code",
    "office 365", "g suite", "as your", "as key", "tick tock", "blue sky", "we chat", "one note", "home brew",
    "post man", "launch pad", "quick time", "gate keeper", "in design", "sketch up", "garage band", "red bus",
    "big basket", "go pro", "mid journey", "pine cone", "band camp", "last pass", "one password", "fast mail",
    "test flight", "air play", "u pay", "u v", "we term", "up stocks", "in drive", "one shot", "tail wind",
    "envy me", "eye am", "you ex", "see name", "face time", "mock up", "source tree", "dead lock", "break point",
    "a wait", "on call", "mac os", "chain of thought", "series a", "big oh", "e to e", "c sharp", "f sharp",
}

EVERYDAY = set('''
robin jewel harsh amber long young sung hung dung ping fang gang min na yang bo tam wan hind lama rim costa marquis
om nana shin taro sang ploy lei tao dong tuba bonny rabbi margarita nadir tamer emir sultan hong lin lan li mala reem
shan pau keno
perplexity comet llama whisper cohere fathom cursor copilot lovable chroma parakeet linear confluence mastodon outlook
azure proton postmark resend warp postman insomnia curl lambda snowflake drizzle sentry amplitude vagrant caddy parcel
bun yarn remix svelte react angular bootstrap storybook flask celery phoenix elixir gleam markdown bash starship
swagger playwright puppeteer biome finder spotlight gatekeeper sidecar arc bartender whimsical mermaid adobe illustrator
acrobat audacity procreate bongo snapdragon canonical aider
'''.split())

# Everyday Hindi and Bangla, as people write them in English letters: a name spelled the same ("Hai", "Ke", "Diya")
# would capitalise the word in every Hinglish or Banglish sentence, so it's left out as an English word would be.
EVERYDAY |= set('''
hai hain ho hu hoon hua hui hue tha thi the ka ki ke ko se me mein main mai par pe tak bhi hi to na nahi mat ab jab
tab kab sab kuch koi kaun kya kyun kaise kahan yahan wahan yeh ye woh wo is us in un mera meri mere tera teri tum tu
aap hum apna apni aur ya lekin phir bas abhi kal aaj din raat log baat kaam ghar dekho suno bolo karo kar kiya diya
diye liya gaya gayi aaya raha rahi sakta chahiye hoga karna dena lena jana aana acha accha theek sahi galat bahut
zyada kam thoda bada naya jaldi sach haan ji
ami tumi apni amra tomra ora keno kothay kokhon kemon ache nai hobe hoy korbo koro jabo eta ota ekhon tokhon aj ar
kintu tobe bhalo kharap onek ektu boro choto notun
'''.split())

def dictionary():
    words = open("/usr/share/dict/words").read().split()
    return {w for w in words if w == w.lower()}, {w.lower() for w in words}

def spelling_checker(words):
    """The words the Mac's spelling checker knows: it has plurals and newer words the 1934 dictionary lacks."""
    binary = os.path.join(tempfile.mkdtemp(), "known")
    subprocess.run(["swiftc", "-O", "-o", binary, os.path.join(HERE, "known.swift")], check=True)
    out = subprocess.run([binary], input="\n".join(words), capture_output=True, text=True, check=True).stdout
    return set(out.split())

def main():
    everyday, any_word = dictionary()
    forms = set()
    for name in LISTS:
        for line in open(os.path.join(HERE, name + ".txt"), encoding="utf-8"):
            parts = line.split("|")
            forms.update(f.strip().lower() for f in (parts[2] if len(parts) > 2 else "").split(","))
    any_word |= spelling_checker(sorted(f for f in forms if f and " " not in f))
    hinted = set()
    if len(sys.argv) > 1:
        rows = list(csv.DictReader(open(sys.argv[1]), delimiter="\t"))
        for row in rows:
            # wrong as heard, right with its own hint: the hint is what fixes it
            if row["spelled"] == "0" and row["with own hint"] == "1":
                hinted.add(row["spelling"])
    seen, lines, hints, dropped = set(), [], [], {"everyday": 0, "forms": 0}
    for name in LISTS:
        for line in open(os.path.join(HERE, name + ".txt"), encoding="utf-8"):
            parts = [p.strip() for p in line.rstrip("\n").split("|")]
            spelling, category = parts[0], parts[1] if len(parts) > 1 else ""
            if not spelling or spelling.lower() in seen or category == "word-name":
                continue
            seen.add(spelling.lower())
            plain = re.fullmatch(r"[A-Za-z][a-z']*", spelling) is not None
            # LINE, REST, RAM: an acronym that is also a word would shout the word
            acronym = re.fullmatch(r"[A-Z]{2,}", spelling) is not None and spelling.lower() in everyday
            if acronym or plain and spelling != spelling.lower() and spelling.lower() in EVERYDAY:
                dropped["everyday"] += 1
                continue
            forms = []
            for form in (parts[2] if len(parts) > 2 else "").split(","):
                form = " ".join(form.split())
                key = form.lower()
                bad = (
                    not form
                    or key == spelling.lower()
                    or key in DROP
                    or any(c in form for c in ":,#/")
                    or (" " not in form and key in any_word)
                    or (" " in form and name in ("names", "desi"))
                )
                if bad:
                    dropped["forms"] += bool(form)
                else:
                    forms.append(form)
            if any(c in spelling for c in ":,#"):
                continue
            lines.append(spelling + (": " + ", ".join(forms) if forms else ""))
            if spelling in hinted and not plain or spelling in hinted and spelling.lower() not in any_word:
                hints.append(spelling)
    # the credit lines scripts/credits.py looks for
    head = "# SPDX-FileCopyrightText: 2026 Shihab Shaharia\n# SPDX-License-Identifier: AGPL-3.0-only\n"
    head += "# Made by scripts/vocabulary/build.py from the lists there. Edit those, not this.\n"
    open(os.path.join(DATA, "vocabulary.txt"), "w").write(head + "\n".join(lines) + "\n")
    open(os.path.join(DATA, "hints.txt"), "w").write(head + "\n".join(hints) + ("\n" if hints else ""))
    print(f"{len(lines)} words, {len(hints)} hints; left out {dropped['everyday']} everyday words and {dropped['forms']} forms")

main()
