"""Offline comparison of lexical strategies for Turkish recall. SYNTHETIC data only.

Measures candidate retrieval (FTS5 unicode61, top 30), which decided the observed miss. It does not
measure the production ranking, validity or budget stages. `stem` is a small hand-written suffix
stripper, NOT a morphological analyser. Run: python scripts/eval_turkish_retrieval.py
"""

import json
import re
import sqlite3
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
LIMIT = 30

# The records and the exact prompt of the live miss, plus distractors. Written AFTER the cause was
# known, and the suffix list below was written with Turkish grammar in view of them: optimistic.
INFLECTION_DOCS = {
    "A": "Lantern: retry queue — HERON-1492 halka tampon kararları. Lantern servisinin yeniden deneme kuyruğu HERON-1492 adlı bir halka tampon. Kapasite: 128 slot. Taşma politikası: dolunca en eski girdi silinir. Taşma testinin adı: TERN-2433. Sıradaki adım: TERN-2433 testini yazmak.",
    "B": "Lantern: ölü mektup arşivi — OSPREY-5127. Lantern servisinde işlenemeyen ölü mektuplar OSPREY-5127 adlı arşivde yedi gün saklanacak. Her gece 03:00'te çalışan bir temizleme işi olacak. Sıradaki adım: bu temizleme işinin testini yazmak.",
    "C": "Fatura ekranı. Faturaların rengi mavi olacak, kullanıcılar tabloyu dışa aktarabilecek.",
    "D": "Kuyu pompası bakımı. Kuyudaki pompanın contası her bahar değiştirilir.",
    "E": "Kapı kartı yetkileri. Kapıların kartları aylık olarak yenilenir.",
    "F": "Sunucu yedekleri. Yedeklerin saklama süresi otuz gündür, gece alınır.",
    "G": "Kullanıcı ayarları. Ayarlardaki dil seçeneği Türkçe ve İngilizcedir.",
    "H": "Test ortamı. Testlerin çalıştığı makine her pazartesi sıfırlanır.",
}
INFLECTION_QUERIES = [
    ("Lantern'da ölü mektuplar nasıl siliniyor ve kuyruk kapasitesi kaç?", "AB"),
    ("kuyruk", "A"),
    ("kuyruğun kapasitesi", "A"),
    ("tamponun taşma politikası", "A"),
    ("arşivdeki mektupları kim siliyor", "B"),
    ("temizleme işleri ne zaman çalışır", "B"),
    ("yedekler kaç gün saklanıyor", "F"),
    ("faturanın rengini değiştirelim", "C"),
    ("pompaların contaları", "D"),
    ("kart yetkisi yenileme", "E"),
    ("kullanıcının dil ayarı", "G"),
    ("kuyu bakımı", "D"),
    ("kuyruk kapasitesi ve yedek saklama süresi", "AF"),
    ("fatura tablosu ile kapı kartları", "CE"),
]

SUFFIXES = sorted(
    """lar ler ları leri ların lerin larda lerde lardan lerden
    ın in un ün nın nin nun nün ım im um üm
    ı i u ü yı yi yu yü nı ni nu nü sı si su sü
    a e ya ye na ne da de ta te nda nde dan den tan ten ndan nden
    ki daki deki taki teki la le yla yle
    dır dir dur dür tır tir tur tür""".split(),
    key=len,
    reverse=True,
)
SOFT = {"ğ": "k", "b": "p", "c": "ç", "d": "t"}


def tr_lower(s):
    return s.replace("I", "ı").replace("İ", "i").lower()


def stem(word):
    w = word
    for _ in range(3):
        for suffix in SUFFIXES:
            if w.endswith(suffix) and len(w) - len(suffix) >= 3:
                w = w[: -len(suffix)]
                break
        else:
            break
    return w[:-1] + SOFT[w[-1]] if w[-1:] in SOFT else w


def tokens(s):
    return re.findall(r"[^\W_]+", s)


def index_text(s, mode):
    return " ".join(stem(t) for t in tokens(tr_lower(s))) if mode == "stem" else s


def query(text, mode, apostrophe):
    clauses = []
    for word in text.split():
        if apostrophe:
            word = re.split(r"['’]", word)[0]
        parts = tokens(word)
        if not parts:
            continue
        if mode == "stem":
            parts = [stem(t) for t in tokens(tr_lower(word))]
        if len(parts) == 1 and mode.startswith("prefix") and len(parts[0]) >= 4:
            clauses.append(f'"{parts[0][: int(mode[6:])]}"*')
        else:
            clauses.append('"' + " ".join(parts) + '"')
    return " OR ".join(clauses)


def run(docs, queries, mode, apostrophe):
    db = sqlite3.connect(":memory:")
    db.execute("create virtual table f using fts5(id unindexed, t, tokenize='unicode61')")
    db.executemany(
        "insert into f values (?, ?)", [(i, index_text(t, mode)) for i, t in docs.items()]
    )
    tp = fp = relevant = 0
    multi = covered = 0
    live = None
    for n, (text, want) in enumerate(queries):
        q = query(text, mode, apostrophe)
        got = (
            {r[0] for r in db.execute("select id from f where f match ? order by bm25(f), id limit ?", (q, LIMIT))}
            if q
            else set()
        )
        tp += len(got & want)
        fp += len(got - want)
        relevant += len(want)
        if len(want) > 1:
            multi += 1
            covered += want <= got
        if n == 0:
            live = sorted(got)
    precision = tp / (tp + fp) if tp + fp else 0.0
    return precision, tp / relevant, fp, f"{covered}/{multi}", live


def main():
    sys.stdout.reconfigure(encoding="utf-8")
    corpus = json.loads(
        (ROOT / "spikes/retrieval-validation/corpus/corpus.json").read_text(encoding="utf-8")
    )
    sets = {}
    for ws in sorted({q["ws"] for q in corpus["queries"]}):
        docs = {
            m["id"]: f"{m['title']}. {m['body']}"
            for m in corpus["memories"]
            if m["ws"] == ws and m["status"] == "current"
        }
        qs = [
            (q["text"], set(q["relevant"]) & set(docs))
            for q in corpus["queries"]
            if q["ws"] == ws and q["mode"] == "current"
        ]
        sets.setdefault("m0b", []).append((docs, [x for x in qs if x[1]]))
    sets["inflection"] = [(INFLECTION_DOCS, [(t, set(w)) for t, w in INFLECTION_QUERIES])]
    for name, parts in sets.items():
        docs, qs = max(parts, key=lambda p: len(p[1]))
        print(f"\n{name}: {len(docs)} records, {len(qs)} queries")
        print("| strategy | precision | recall | false positives | multi-topic covered | live prompt gets |")
        print("|---|---|---|---|---|---|")
        for label, mode, apostrophe in [
            ("exact (current)", "exact", False),
            ("exact + apostrophe", "exact", True),
            ("prefix 5 + apostrophe", "prefix5", True),
            ("prefix 4 + apostrophe", "prefix4", True),
            ("light suffix stripping + apostrophe", "stem", True),
        ]:
            p, r, fp, multi, live = run(docs, qs, mode, apostrophe)
            shown = ",".join(live) if name == "inflection" else "-"
            print(f"| {label} | {p:.2f} | {r:.2f} | {fp} | {multi} | {shown} |")


if __name__ == "__main__":
    main()
