#!/usr/bin/env python3
from hashlib import sha256
import json
import re
import subprocess
import sys
from pathlib import Path

SOURCE_ROOT = Path(sys.argv[1] if len(sys.argv) > 1 else "/mnt/Mythos/_projeler/_testler").resolve()
OUT_ROOT = Path(sys.argv[2] if len(sys.argv) > 2 else "data/study").resolve()
LETTERS = ["A", "B", "C", "D", "E"]

MODULES = [
    ("bilgisayar-donanimi", "YBS 2023", "Bilgisayar Donanımı", "datas"),
    ("hukuk", "İBF 1001", "Hukukun Temel Kavramları", "datas"),
    ("isletme-bilimi", "İBF 1003", "İşletme Bilimi", "datas"),
    ("teknolojik-arastirma", "YBS 2019", "Teknolojik Araştırma Yöntemleri", "datas"),
    ("ybs3003-mesleki-yabanci-dil", "YBS 3003", "Mesleki Yabancı Dil", "DATA"),
]


def clean_id(raw: str) -> str:
    return re.sub(r"[^a-zA-Z0-9_-]", "_", raw)


def strip_question_count_suffix(label: str) -> str:
    return re.sub(r"\s*\(\s*\d+\s+soru\s*\)\s*$", "", label, flags=re.IGNORECASE).strip()


def has_unit_or_week_prefix(topic: str) -> bool:
    return bool(re.match(r"^(?:unit|hafta|bölüm|ders)\s*\d+", topic, flags=re.IGNORECASE))


def classify_axis(mod_id: str, stem: str):
    low = stem.lower()
    if mod_id == "bilgisayar-donanimi":
        if low == "pdf1":
            return "PDF 1", 1
        if low == "pdf2":
            return "PDF 2", 2
        if low == "pdf3":
            return "PDF 3", 3
        if "sensor" in low or "raspberry" in low:
            return "Sensör", 4
        return strip_question_count_suffix(stem)[:10], 99

    if re.fullmatch(r"vize\d*", low):
        return "Vize", 100
    if re.fullmatch(r"final\d*", low):
        return "Final", 200
    m = re.fullmatch(r"h?(\d+)", low)
    if m:
        week = int(m.group(1))
        return f"H{week}", week
    return strip_question_count_suffix(stem)[:10], 999


def classify_file(mod_id: str, stem: str, first_item: dict):
    low = stem.lower()
    if mod_id == "bilgisayar-donanimi":
        if low == "pdf1":
            return "vize", "konu", 1, "PDF 1 — Bilgisayarın Tarihçesi"
        if low == "pdf2":
            return "vize", "konu", 2, "PDF 2 — Bilgisayarın Mimari Yapısı"
        if low == "pdf3":
            return "final", "konu", 3, "PDF 3 — Temel Bileşenler & Kasa"
        if "sensor" in low or "raspberry" in low:
            return "final", "deneme", 0, strip_question_count_suffix("Sensörler ve Raspberry Pi (55 Soru)")
        return "final", "konu", 99, strip_question_count_suffix(stem)

    m = re.fullmatch(r"vize(\d*)", low)
    if m:
        num = int(m.group(1)) if m.group(1) else 1
        label = "Vize Denemesi" if not m.group(1) else f"Vize Denemesi {num}"
        return "vize", "deneme", num, label

    m = re.fullmatch(r"final(\d*)", low)
    if m:
        num = int(m.group(1)) if m.group(1) else 1
        label = "Final Denemesi" if not m.group(1) else f"Final Denemesi {num}"
        return "final", "deneme", num, label

    m = re.fullmatch(r"h?(\d+)", low)
    if m:
        week = int(m.group(1))
        term = "vize" if week <= 7 else "final"
        topic = strip_question_count_suffix(
            (first_item.get("domain_name") or first_item.get("kategori") or "").strip()
        )
        if not topic:
            label = f"Hafta {week}"
        elif has_unit_or_week_prefix(topic):
            label = topic
        else:
            label = f"Hafta {week} — {topic}"
        return term, "konu", 100 + week, label

    return "final", "konu", 999, strip_question_count_suffix(stem)


def normalize_question(mod_id: str, test_id: str, idx: int, item: dict):
    if not isinstance(item, dict):
        return None

    if "secenekler" in item and "metin" in item:
        q_text = str(item.get("metin") or "").strip()
        opts_list = item.get("secenekler") or []
        if not q_text or not isinstance(opts_list, list) or len(opts_list) < 2:
            return None
        options = {LETTERS[i]: str(v).strip() for i, v in enumerate(opts_list[:5])}
        c_idx = item.get("dogruCevap")
        if isinstance(c_idx, int) and 0 <= c_idx < len(opts_list[:5]):
            correct = LETTERS[c_idx]
        elif isinstance(c_idx, str) and c_idx.upper() in options:
            correct = c_idx.upper()
        else:
            return None
        overall = str(item.get("explanation") or "").strip()
        explanations = {}
        wrong_raw = item.get("wrongExplanations")
        if isinstance(wrong_raw, dict):
            for k, v in wrong_raw.items():
                if str(k).isdigit() and int(k) < len(LETTERS):
                    explanations[LETTERS[int(k)]] = str(v).strip()
                elif str(k).upper() in options:
                    explanations[str(k).upper()] = str(v).strip()
        elif isinstance(wrong_raw, list):
            for i, v in enumerate(wrong_raw[:5]):
                if v:
                    explanations[LETTERS[i]] = str(v).strip()
        if overall and correct not in explanations:
            explanations[correct] = overall
        domain = str(item.get("kategori") or "").strip()
    else:
        q_text = str(item.get("question") or "").strip()
        opts_raw = item.get("options")
        correct = str(item.get("correct_option") or "").strip().upper()
        if not q_text or not isinstance(opts_raw, dict) or correct not in opts_raw:
            return None
        options = {k.upper(): str(v).strip() for k, v in opts_raw.items() if k.upper() in LETTERS}
        if correct not in options:
            return None
        overall = str(item.get("overall_explanation") or "").strip()
        explanations = {}
        exp_raw = item.get("explanations")
        if isinstance(exp_raw, dict):
            for k, v in exp_raw.items():
                ku = str(k).upper()
                if ku in options and v:
                    explanations[ku] = str(v).strip()
        domain = str(item.get("domain_name") or "").strip()

    qid_hash = sha256(f"{test_id}:{idx}:{q_text}".encode("utf-8")).hexdigest()[:16]
    qid = f"{mod_id[:12]}:{qid_hash}"
    return {
        "id": qid,
        "question": q_text,
        "options": options,
        "correct_option": correct,
        "overall_explanation": overall,
        "explanations": explanations,
        "domain_name": domain,
    }


def main():
    tests_dir = OUT_ROOT / "tests"
    tests_dir.mkdir(parents=True, exist_ok=True)
    for old in tests_dir.glob("*.json"):
        old.unlink()

    modules_out = []
    answer_key = {}
    total_tests = 0
    total_questions = 0

    for mod_id, code, title, data_dir_name in MODULES:
        data_dir = SOURCE_ROOT / mod_id / data_dir_name
        if not data_dir.is_dir():
            print(f"[WARN] Missing dir: {data_dir}", file=sys.stderr)
            continue
        buckets = {"vize": [], "final": []}
        for path in sorted(data_dir.glob("*.json")):
            if path.name.lower() == "sozluk.json":
                continue
            try:
                raw = json.loads(path.read_text(encoding="utf-8"))
            except Exception as err:
                print(f"[WARN] Skipping {path}: {err}", file=sys.stderr)
                continue
            if not isinstance(raw, list) or not raw:
                continue
            test_id = clean_id(f"{mod_id}__{path.stem}")
            term, kind, sort_key, label = classify_file(mod_id, path.stem, raw[0])
            axis_label, axis_order = classify_axis(mod_id, path.stem)
            normalized = []
            for idx, item in enumerate(raw):
                nq = normalize_question(mod_id, test_id, idx, item)
                if nq:
                    normalized.append(nq)
                    answer_key[nq["id"]] = {
                        "correct": nq["correct_option"],
                        "test": test_id,
                        "module": mod_id,
                        "axis": axis_label,
                        "axis_order": axis_order,
                    }
            if not normalized:
                continue
            (tests_dir / f"{test_id}.json").write_text(
                json.dumps(normalized, ensure_ascii=False, separators=(",", ":")),
                encoding="utf-8",
            )
            buckets[term].append({
                "id": test_id,
                "title": label,
                "kind": kind,
                "count": len(normalized),
                "_sort": sort_key,
            })
            total_tests += 1
            total_questions += len(normalized)

        for term in ("vize", "final"):
            buckets[term].sort(key=lambda t: (0 if t["kind"] == "deneme" else 1, t["_sort"], t["title"]))
            for t in buckets[term]:
                del t["_sort"]

        modules_out.append({
            "id": mod_id,
            "code": code,
            "title": title,
            "vize": buckets["vize"],
            "final": buckets["final"],
            "total_tests": len(buckets["vize"]) + len(buckets["final"]),
            "total_questions": sum(t["count"] for t in buckets["vize"]) + sum(t["count"] for t in buckets["final"]),
        })

    (OUT_ROOT / "modules.json").write_text(
        json.dumps(modules_out, ensure_ascii=False, indent=2),
        encoding="utf-8",
    )
    (OUT_ROOT / "answer-key.json").write_text(
        json.dumps(answer_key, ensure_ascii=False, separators=(",", ":")),
        encoding="utf-8",
    )
    print(f"Exported {len(modules_out)} modules, {total_tests} tests, {total_questions} questions -> {OUT_ROOT}")
    linker = Path(__file__).resolve().parent / "link-notes-tests.py"
    if (
        linker.is_file()
        and (OUT_ROOT / "note-test-map.json").is_file()
        and (OUT_ROOT / "catalog.json").is_file()
        and (OUT_ROOT / "modules.json").is_file()
    ):
        subprocess.run([sys.executable, str(linker), str(OUT_ROOT)], check=True)


if __name__ == "__main__":
    main()
