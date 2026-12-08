"""Development-only reference for the M5-E5 Granite validation.

Runs the upstream implementation (Hugging Face transformers + torch, CPU, float32, eager
attention, no remote code, no network) on SYNTHETIC text. It is never a product dependency.

    python tools/reference/granite_reference.py <model-dir> <golden.json> <states.safetensors>

The golden file (token ids and final vectors) belongs in the repository; the hidden states are
large and stay outside it.
"""
import json
import os
import sys

os.environ["HF_HUB_OFFLINE"] = "1"
os.environ["TRANSFORMERS_OFFLINE"] = "1"
os.environ["HF_HUB_DISABLE_TELEMETRY"] = "1"

import torch
import transformers
from safetensors.torch import save_file
from transformers import AutoModel, AutoTokenizer

MAX_TOKENS = 512

# Synthetic text only.
BASE = [
    ("en-short", "The cat sat on the mat."),
    ("en-fact", "The billing service stores invoices in PostgreSQL."),
    ("en-question", "Which database does the billing service use for invoices?"),
    ("tr-short", "Kedi paspasın üzerinde oturuyordu."),
    ("tr-fact", "Fatura servisi faturaları PostgreSQL içinde saklıyor."),
    ("tr-question", "Fatura servisi hangi veritabanını kullanıyor?"),
    ("tr-casing", "İSTANBUL'DA ışık ve IŞIK, İNEK ve inek"),
    ("tr-decomposed", "Şükrü Çağlar öğleden sonra geldi."),
    ("mixed", "Deploy işlemi Friday 14:30'da yapılacak; rollback planı hazır 🚀 東京."),
    ("code-rust", "pub fn open(path: &Path) -> Result<Vault, StorageError> {\n    let db = Connection::open(path)?;\n    Ok(Vault { db })\n}"),
    ("code-sql", "SELECT id, total FROM invoices WHERE paid_at IS NULL ORDER BY created_at DESC LIMIT 10;"),
    ("identifiers", "ERR_CONN_RESET in src/net/retry_policy.rs:142 (commit 4e8736f, v2.1.0-rc.3)"),
    ("whitespace", "   \n\n\t  "),
    ("one-letter", "a"),
    ("empty", ""),
]

# Lengths around the local attention window (64 on each side) and the token limit, special tokens
# included.
LENGTHS = [3, 63, 64, 65, 66, 67, 128, 129, 130, 131, 200, 511, 512, 513]
WORDS = (
    "kedi bahçede oynuyor and the invoice service writes every record to the database "
    "sonra rapor hazırlanır while the worker retries a failed request "
).split()

# Cases whose hidden states are kept.
TRACED = {"en-short", "tr-fact", "code-rust", "len-65", "len-66", "len-130", "len-200", "len-512"}


def n_tokens(tok, text):
    return len(tok(text, add_special_tokens=True)["input_ids"])


def text_of(tok, target):
    """A text that tokenises to exactly `target` tokens."""
    text, i = "", 0
    while True:
        longer = (text + " " + WORDS[i % len(WORDS)]).strip()
        if n_tokens(tok, longer) > target:
            break
        text, i = longer, i + 1
    while n_tokens(tok, text) < target:
        text += " a"
    assert n_tokens(tok, text) == target, (target, n_tokens(tok, text))
    return text


def main():
    model_dir, out, states_out = sys.argv[1:4]
    torch.set_grad_enabled(False)
    tok = AutoTokenizer.from_pretrained(model_dir, local_files_only=True, trust_remote_code=False)
    model = AutoModel.from_pretrained(
        model_dir,
        local_files_only=True,
        trust_remote_code=False,
        dtype=torch.float32,
        attn_implementation="eager",
    ).eval()
    cases = list(BASE)
    cases += [(f"len-{n}", text_of(tok, n)) for n in LENGTHS]
    cases.append(("long-over-limit", " ".join(WORDS) * 60))

    def embed(texts):
        enc = tok(texts, padding=True, truncation=True, max_length=MAX_TOKENS, return_tensors="pt")
        res = model(**enc, output_hidden_states=True)
        vec = torch.nn.functional.normalize(res.last_hidden_state[:, 0], p=2, dim=1)
        return enc, res, vec

    result = {
        "torch": torch.__version__,
        "transformers": transformers.__version__,
        "model_class": type(model).__name__,
        "max_tokens": MAX_TOKENS,
        "cases": [],
    }
    states = {}
    singles = []
    for name, text in cases:
        enc, res, vec = embed([text])
        singles.append(vec[0])
        result["cases"].append(
            {
                "name": name,
                "text": text,
                "ids": enc["input_ids"][0].tolist(),
                "untruncated_len": n_tokens(tok, text),
                "vector": vec[0].tolist(),
            }
        )
        if name in TRACED:
            # embeddings output, then one state per layer; the final norm output is separate
            hs = list(res.hidden_states) + [res.last_hidden_state]
            states[name] = torch.stack([h[0] for h in hs]).contiguous()
    _, _, batched = embed([t for _, t in cases])
    result["reference_batch_max_abs"] = float((batched - torch.stack(singles)).abs().max())
    with open(out, "w", encoding="utf-8", newline="\n") as f:
        json.dump(result, f, ensure_ascii=False)
    save_file(states, states_out)
    print("cases", len(result["cases"]), "states per case", next(iter(states.values())).shape[0],
          "reference batch max abs", result["reference_batch_max_abs"])


if __name__ == "__main__":
    main()
