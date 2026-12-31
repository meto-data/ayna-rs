from hashlib import sha256
import json
import re
import sys
from pathlib import Path
from urllib.parse import unquote
from bs4 import BeautifulSoup
import bleach

root = Path(sys.argv[1]).resolve()
output = Path(sys.argv[2])
scope = (root / "0-ybs-notlari").resolve()
output.mkdir(parents=True, exist_ok=True)
manifest = []
tags = set(bleach.sanitizer.ALLOWED_TAGS) | set("p h1 h2 h3 h4 h5 h6 pre span div table thead tbody tr td th img hr br s del details summary figure figcaption math semantics annotation mrow mi mo mn mtext msup msub mfrac msqrt mtable mtr mtd mover munderover msubsup".split())
for path in sorted(scope.rglob("*.html")):
    if not path.resolve().is_relative_to(scope):
        continue
    doc = BeautifulSoup(path.read_text(), "html.parser")
    article = doc.find("article")
    if not article:
        continue
    for element in article.find_all(["script", "style", "iframe", "object", "form", "button"]):
        element.decompose()
    for img in article.find_all("img"):
        src = img.get("src", "")
        target = (path.parent / unquote(src.split("?")[0])).resolve()
        if src and target.is_relative_to(scope) and target.is_file() and target.suffix.lower() in {".png", ".jpg", ".jpeg", ".webp", ".gif", ".avif"}:
            import base64
            kind = target.suffix[1:].lower().replace("jpg", "jpeg")
            img["src"] = f"data:image/{kind};base64," + base64.b64encode(target.read_bytes()).decode()
        else:
            img.replace_with(img.get("alt") or "[Görsel bu pakete dahil değil]")
    for link in article.find_all("a"):
        link.unwrap()
    html = bleach.clean(str(article), tags=tags|{"article"}, attributes={"img":["src","alt"],"td":["colspan","rowspan"],"th":["scope","colspan","rowspan"],"annotation":["encoding"],"ol":["start"],"*":["class","id"]}, protocols={"data"}, strip=True)
    key = f"note-{len(manifest)}"
    title = doc.title.get_text(strip=True) if doc.title else path.stem
    (output / f"{key}.json").write_text(json.dumps({"title":title,"html":html},ensure_ascii=False))
    manifest.append({"id":key,"title":title,"course":path.relative_to(scope).parts[0] if path.parent != scope else "YBS"})
questions = {}
for course, slug in [("Bilgisayar Donanımı","bilgisayar-donanimi"), ("İşletme Bilimi","isletme-bilimi"), ("Teknolojik Araştırma Yöntemleri","teknolojik-arastirma")]:
  for js in (root / "static" / f"{slug}-module" / "assets").glob("*.js"):
    source = js.read_text()
    for literal in re.findall(r'JSON\.parse\(`((?:\\.|[^`\\])*)`\)', source):
        if "correct_option" not in literal:
            continue
        try:
            items = json.loads(literal)
        except json.JSONDecodeError:
            continue
        if not isinstance(items, list):
            continue
        for item in items:
            if isinstance(item,dict) and isinstance(item.get("options"),dict) and item.get("correct_option") in item["options"] and item.get("question"):
                item["study_course"] = course
                if slug != "bilgisayar-donanimi":
                    item["id"] = slug + ":" + sha256(item["question"].encode()).hexdigest()[:20]
                questions[(slug,item["question"])] = item
if not questions:
    raise SystemExit("Bilgisayar Donanımı soru bankası bulunamadı")
(output / "quiz.json").write_text(json.dumps(list(questions.values()),ensure_ascii=False))
(output / "catalog.json").write_text(json.dumps(manifest,ensure_ascii=False))
print(len(manifest), "not,", len(questions), "soru")
