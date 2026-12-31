import json
import sys
from pathlib import Path

OUT_ROOT = Path(sys.argv[1] if len(sys.argv) > 1 else "data/study").resolve()


def main():
    map_path = OUT_ROOT / "note-test-map.json"
    catalog_path = OUT_ROOT / "catalog.json"
    modules_path = OUT_ROOT / "modules.json"

    mapping = json.loads(map_path.read_text(encoding="utf-8"))
    catalog = json.loads(catalog_path.read_text(encoding="utf-8"))
    modules = json.loads(modules_path.read_text(encoding="utf-8"))

    rename_and_link = mapping.get("rename_and_link") or {}
    extra_note_links = mapping.get("extra_note_links") or {}

    note_by_id = {note["id"]: note for note in catalog}
    test_index = {}
    for mod in modules:
        for term in ("vize", "final"):
            for test in mod.get(term, []):
                test_index[test["id"]] = (mod["id"], term, test)

    for test_id, note_id in rename_and_link.items():
        if test_id not in test_index:
            raise SystemExit(f"Unknown test_id in rename_and_link: {test_id}")
        if note_id not in note_by_id:
            raise SystemExit(f"Unknown note_id in rename_and_link: {note_id}")
        _, _, test = test_index[test_id]
        if test.get("kind") == "deneme":
            raise SystemExit(f"Refusing to rename deneme test in rename_and_link: {test_id}")

    for test_id, note_ids in extra_note_links.items():
        if test_id not in test_index:
            raise SystemExit(f"Unknown test_id in extra_note_links: {test_id}")
        for note_id in note_ids:
            if note_id not in note_by_id:
                raise SystemExit(f"Unknown note_id in extra_note_links: {note_id}")

    renamed_count = 0
    note_tests = {note["id"]: [] for note in catalog}
    seen_links = set()

    def attach(note_id, test_id):
        key = (note_id, test_id)
        if key in seen_links:
            return
        seen_links.add(key)
        mod_id, term, test = test_index[test_id]
        note_tests[note_id].append({
            "id": test["id"],
            "title": test["title"],
            "term": term,
            "kind": test["kind"],
            "count": test["count"],
            "module": mod_id,
        })

    for test_id, note_id in rename_and_link.items():
        _, _, test = test_index[test_id]
        target_title = note_by_id[note_id]["title"]
        if test.get("kind") != "deneme" and test["title"] != target_title:
            test["title"] = target_title
            renamed_count += 1
        attach(note_id, test_id)

    for test_id, note_ids in extra_note_links.items():
        for note_id in note_ids:
            attach(note_id, test_id)

    for note in catalog:
        items = note_tests[note["id"]]
        items.sort(key=lambda t: (0 if t["term"] == "vize" else 1, 0 if t["kind"] == "konu" else 1, t["id"]))
        note["tests"] = items

    modules_path.write_text(json.dumps(modules, ensure_ascii=False, indent=2), encoding="utf-8")
    catalog_path.write_text(json.dumps(catalog, ensure_ascii=False, indent=2), encoding="utf-8")

    linked_notes = sum(1 for note in catalog if note["tests"])
    total_links = sum(len(note["tests"]) for note in catalog)
    print(f"Linked {total_links} tests onto {linked_notes}/{len(catalog)} notes (renamed {renamed_count} tests) -> {OUT_ROOT}")


if __name__ == "__main__":
    main()