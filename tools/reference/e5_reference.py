"""Development-only reference for the M5-C real-model validation.

Runs the upstream implementation (Hugging Face transformers + torch, CPU, float32) on SYNTHETIC
text and writes token ids and embeddings as a golden file. It is never a product dependency: the
Rust code does not call it, and nothing here is installed or required by the repository build.
It reads the model directory it is given and uses no network (local_files_only).

    python tools/reference/e5_reference.py <model-dir> <out.json>
"""
import json
import sys

import torch
from transformers import AutoModel, AutoTokenizer

MAX_TOKENS = 512
TEMPLATES = {"document": "passage: {text}", "query": "query: {text}"}

# Synthetic text only: Turkish and English, casing, Unicode forms, symbols, empty input.
BASE = [
    ("en-short", "The cat sat on the mat."),
    ("tr-short", "Kedi paspasın üzerinde oturuyordu."),
    ("tr-casing", "İSTANBUL'DA ışık ve IŞIK, İNEK ve inek"),
    ("tr-composed", "Şükrü Çağlar öğleden sonra geldi."),
    ("tr-decomposed", "S\u0327u\u0308kru\u0308 C\u0327ag\u0306lar o\u0308g\u0306leden sonra geldi."),
    ("mixed-symbols", "Toplantı 14:30'da 🚀 東京 ve Ankara arasında."),
    ("numbers", "Fatura no: 2026-0042, tutar 1.234,56 TL (KDV dahil)."),
    ("en-question", "Which database does the billing service use for invoices?"),
    ("tr-question", "Fatura servisi hangi veritabanını kullanıyor?"),
    ("en-fact", "The billing service stores invoices in PostgreSQL."),
    ("tr-fact", "Fatura servisi faturaları PostgreSQL içinde saklıyor."),
    ("whitespace", "   "),
    ("empty", ""),
]


def build_cases(tok):
    cases = [(name, text) for name, text in BASE]
    unit = "Kedi ve köpek bahçede oynuyor. The cat and the dog play in the garden. "
    long_text = unit * 60
    cases.append(("long-over-limit", long_text))
    # texts whose tokenised prompt is exactly 511, 512 and 513 tokens (document template)
    word = " kedi"
    for target in (511, 512, 513):
        n = 1
        while True:
            text = "x" + word * n
            ids = tok("passage: " + text, add_special_tokens=True)["input_ids"]
            if len(ids) >= target:
                break
            n += 1
        cases.append((f"boundary-{target}", text))
    return cases


def main():
    model_dir, out = sys.argv[1], sys.argv[2]
    tok = AutoTokenizer.from_pretrained(model_dir, local_files_only=True)
    model = AutoModel.from_pretrained(model_dir, local_files_only=True, torch_dtype=torch.float32).eval()
    cases = build_cases(tok)

    def encode_batch(prompts):
        enc = tok(prompts, padding=True, truncation=True, max_length=MAX_TOKENS, return_tensors="pt")
        with torch.no_grad():
            hidden = model(**enc).last_hidden_state
        mask = enc["attention_mask"].unsqueeze(-1).to(hidden.dtype)
        pooled = (hidden * mask).sum(1) / mask.sum(1)
        pooled = torch.nn.functional.normalize(pooled, p=2, dim=1)
        return pooled

    result = {
        "model_dir_revision_note": "see the package manifest",
        "max_tokens": MAX_TOKENS,
        "torch": torch.__version__,
        "templates": TEMPLATES,
        "cases": [],
    }
    for purpose, template in TEMPLATES.items():
        for name, text in cases:
            prompt = template.replace("{text}", text, 1)
            full_ids = tok(prompt, add_special_tokens=True)["input_ids"]
            enc = tok(prompt, add_special_tokens=True, truncation=True, max_length=MAX_TOKENS)
            vec = encode_batch([prompt])[0].tolist()
            result["cases"].append(
                {
                    "name": name,
                    "purpose": purpose,
                    "text": text,
                    "ids": enc["input_ids"],
                    "untruncated_len": len(full_ids),
                    "vector": vec,
                }
            )
    json.dump(result, open(out, "w", encoding="utf-8"), ensure_ascii=False)
    print("cases", len(result["cases"]))


if __name__ == "__main__":
    main()
