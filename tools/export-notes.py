#!/usr/bin/env python3
import html
import json
import re
import subprocess
import sys
from pathlib import Path
from urllib.parse import unquote

import bleach
import markdown
import yaml
from bs4 import BeautifulSoup, NavigableString
from PIL import Image, ImageOps

CONTENT_ROOT = Path(
    sys.argv[1] if len(sys.argv) > 1 else "/home/logos/noetic-papers/content/0-ybs-notlari"
).resolve()
PUBLIC_ROOT = Path(
    sys.argv[2] if len(sys.argv) > 2 else "/home/logos/noetic-papers/public/0-ybs-notlari"
).resolve()
OUT_ROOT = Path(sys.argv[3] if len(sys.argv) > 3 else "data/study").resolve()
SITE_PUBLIC_ROOT = Path(
    sys.argv[4]
    if len(sys.argv) > 4
    else (PUBLIC_ROOT.parent if PUBLIC_ROOT.name == "0-ybs-notlari" else PUBLIC_ROOT)
).resolve()

COURSE_MAP = {
    "ybs1001-hukukun-temel-kavramlari": (1, "Hukukun Temel Kavramları"),
    "YBS1003-isletme-bilimi": (2, "İşletme Bilimi"),
    "YBS2023-bilgisayar-donanimi": (3, "Bilgisayar Donanımı"),
    "YBS3003-mesleki-yabanci-dil": (4, "Mesleki Yabancı Dil"),
    "YBS3005-teknolojik-arastirma-yontemleri": (5, "Teknolojik Araştırma Yöntemleri"),
    "YBS3023-bilisim_sistemleri_analizi": (6, "Bilişim Sistemleri Analizi"),
}

BASE_ALLOWED_TAGS = set(bleach.sanitizer.ALLOWED_TAGS) | {
    "article",
    "p",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "pre",
    "span",
    "div",
    "table",
    "thead",
    "tbody",
    "tr",
    "td",
    "th",
    "img",
    "hr",
    "br",
    "s",
    "del",
    "details",
    "summary",
    "figure",
    "figcaption",
    "math",
    "semantics",
    "annotation",
    "mrow",
    "mi",
    "mo",
    "mn",
    "mtext",
    "msup",
    "msub",
    "mfrac",
    "msqrt",
    "mtable",
    "mtr",
    "mtd",
    "mover",
    "munderover",
    "msubsup",
}

ALLOWED_TAGS = BASE_ALLOWED_TAGS | {"a"}
REF_ALLOWED_TAGS = BASE_ALLOWED_TAGS - {"img"}

ALLOWED_ATTRS = {
    "a": ["class", "role", "data-ref-kind", "data-ref-id", "data-ref-anchor", "data-ref-title"],
    "img": ["src", "alt", "loading", "decoding"],
    "td": ["colspan", "rowspan"],
    "th": ["scope", "colspan", "rowspan"],
    "annotation": ["encoding"],
    "ol": ["start"],
    "*": ["class", "id"],
}

SVG_ALLOWED_TAGS = {
    "svg": "svg",
    "g": "g",
    "path": "path",
    "rect": "rect",
    "circle": "circle",
    "ellipse": "ellipse",
    "line": "line",
    "polyline": "polyline",
    "polygon": "polygon",
    "text": "text",
    "tspan": "tspan",
    "defs": "defs",
    "marker": "marker",
    "clippath": "clipPath",
    "title": "title",
}

SVG_STANDALONE_EXTRA_TAGS = {
    "style": "style",
    "desc": "desc",
}

SVG_DROP_SUBTREE_TAGS = {
    "script",
    "foreignobject",
    "iframe",
    "object",
    "embed",
    "image",
    "a",
}

SVG_ALLOWED_ATTRS = {
    "class": "class",
    "id": "id",
    "role": "role",
    "aria-label": "aria-label",
    "aria-roledescription": "aria-roledescription",
    "data-id": "data-id",
    "xmlns": "xmlns",
    "viewbox": "viewBox",
    "width": "width",
    "height": "height",
    "preserveaspectratio": "preserveAspectRatio",
    "transform": "transform",
    "fill": "fill",
    "fill-opacity": "fill-opacity",
    "fill-rule": "fill-rule",
    "stroke": "stroke",
    "stroke-opacity": "stroke-opacity",
    "stroke-width": "stroke-width",
    "stroke-dasharray": "stroke-dasharray",
    "stroke-dashoffset": "stroke-dashoffset",
    "stroke-linecap": "stroke-linecap",
    "stroke-linejoin": "stroke-linejoin",
    "stroke-miterlimit": "stroke-miterlimit",
    "opacity": "opacity",
    "clip-path": "clip-path",
    "clip-rule": "clip-rule",
    "marker-start": "marker-start",
    "marker-mid": "marker-mid",
    "marker-end": "marker-end",
    "color": "color",
    "font-family": "font-family",
    "font-size": "font-size",
    "font-style": "font-style",
    "font-weight": "font-weight",
    "text-anchor": "text-anchor",
    "dominant-baseline": "dominant-baseline",
    "alignment-baseline": "alignment-baseline",
    "letter-spacing": "letter-spacing",
    "word-spacing": "word-spacing",
    "xml:space": "xml:space",
    "style": "style",
    "d": "d",
    "x": "x",
    "y": "y",
    "x1": "x1",
    "y1": "y1",
    "x2": "x2",
    "y2": "y2",
    "dx": "dx",
    "dy": "dy",
    "cx": "cx",
    "cy": "cy",
    "r": "r",
    "rx": "rx",
    "ry": "ry",
    "points": "points",
    "pathlength": "pathLength",
    "markerwidth": "markerWidth",
    "markerheight": "markerHeight",
    "markerunits": "markerUnits",
    "refx": "refX",
    "refy": "refY",
    "orient": "orient",
    "clippathunits": "clipPathUnits",
}

SVG_URL_REF_ATTRS = {"marker-start", "marker-mid", "marker-end", "clip-path", "fill", "stroke"}
SVG_FRAGMENT_URL_RE = re.compile(r"^url\(\s*#[a-zA-Z0-9_-]+\s*\)$")
SVG_UNSAFE_STYLE_RE = re.compile(r"(?:url\s*\(|expression\s*\(|javascript:|@import)", re.IGNORECASE)
SVG_UNSAFE_CSS_RE = re.compile(r"(?:expression\s*\(|javascript:|@import)", re.IGNORECASE)
SVG_ANY_URL_RE = re.compile(r"url\s*\(([^)]*)\)", re.IGNORECASE)
MERMAID_SLOT_PREFIX = "AYNAMERMAIDSVGSLOT"
MERMAID_SLOT_SUFFIX = "ENDTOKEN"
MAX_MEDIA_WIDTH = 1280

REF_ALLOWED_ATTRS = {
    "td": ["colspan", "rowspan"],
    "th": ["scope", "colspan", "rowspan"],
    "annotation": ["encoding"],
    "ol": ["start"],
    "*": ["class"],
}

IMAGE_EXTS = {".png", ".jpg", ".jpeg", ".webp", ".gif", ".avif", ".svg"}

BOILERPLATE_HEADINGS = {
    "ön bilgi",
    "bürokrasiye değgin",
    "bürokrasiye degin",
    "derse değgin",
    "derse degin",
    "derse dair",
    "derse aşkın",
    "sınava dair",
    "sınavla ilgili",
    "ölçme, değerlendirme ve sınav usulleri",
    "uygulama ve araştırma şartnameleri",
    "uygulama ve proje şartları",
    "uygulama ve proje şartnameleri",
    "kavramsal çerçeve",
    "kavramsal çerçeve ve açıklamalar",
    "kavramlar ve tanımlar",
    "işlenen başlıklar ve ayrımlar",
    "işlenen konular ve ayrımlar",
}

LECTURE_START_MARKERS = {"derse değgin", "derse degin", "derse dair"}

TR_ASCII_MAP = str.maketrans("çğıöşüÇĞİÖŞÜ", "cgiosuCGIOSU")
EXTERNAL_SCHEME_RE = re.compile(r"^(?:https?|mailto|tel|ftp|data|javascript):", re.IGNORECASE)
STRIP_TAGS = ["script", "style", "iframe", "object", "form", "button"]


def turkish_lower(text: str) -> str:
    return text.replace("I", "ı").replace("İ", "i").lower()


def turkish_cap_first(text: str) -> str:
    if not text:
        return text
    first = text[0]
    if first == "i":
        return "İ" + text[1:]
    if first == "ı":
        return "I" + text[1:]
    return first.upper() + text[1:]


def norm_slug(text: str, strip_leading_num: bool = False) -> str:
    t = turkish_lower(text.strip())
    if strip_leading_num:
        t = re.sub(r"^\d+[-–—_.\s]+", "", t)
    t = re.sub(r"[\s\-_,.:;!?()\[\]{}]+", "-", t)
    return t.strip("-")


def tr_ascii_slug(text: str, strip_leading_num: bool = False) -> str:
    return norm_slug(text.translate(TR_ASCII_MAP), strip_leading_num=strip_leading_num)


def clean_course_info(folder_name: str) -> tuple[int, str]:
    if folder_name in COURSE_MAP:
        return COURSE_MAP[folder_name]
    low = folder_name.lower()
    for key, val in COURSE_MAP.items():
        if key.lower() == low:
            return val
    cleaned = re.sub(r"^(?:ybs|ibf|İbf|isletme)\s*\d+[-_]*", "", folder_name, flags=re.IGNORECASE)
    cleaned = re.sub(r"[-_]+", " ", cleaned).strip()
    if not cleaned:
        cleaned = folder_name
    return 99, " ".join(turkish_cap_first(w) for w in cleaned.split())


def split_frontmatter(raw: str) -> tuple[dict, str]:
    if not raw.startswith("---"):
        return {}, raw
    parts = raw.split("---", 2)
    if len(parts) < 3:
        return {}, raw
    try:
        meta = yaml.safe_load(parts[1]) or {}
        if not isinstance(meta, dict):
            meta = {}
    except Exception:
        meta = {}
    return meta, parts[2]


def preprocess_markdown(body: str) -> str:
    def replace_embed(match):
        inner = match.group(1).strip()
        target = inner.split("|", 1)[0].strip()
        alt = inner.split("|", 1)[1].strip() if "|" in inner else Path(target).stem
        if Path(target).suffix.lower() in IMAGE_EXTS:
            return f"![{alt}]({target})"
        return ""

    def replace_wikilink(match):
        inner = match.group(1).strip()
        if "|" in inner:
            raw_ref, display = inner.split("|", 1)
            raw_ref = raw_ref.strip()
            display = display.strip()
        else:
            raw_ref = inner
            if "#" in inner:
                target_part, anchor_part = inner.split("#", 1)
                display = anchor_part.strip() if not target_part.strip() else target_part.strip().split("/")[-1]
            else:
                display = inner.split("/")[-1].strip()
        if not raw_ref:
            return html.escape(display)
        if not display:
            display = raw_ref.split("#", 1)[-1].split("/")[-1].strip() or raw_ref
        return f'<a class="internal" href="{html.escape(raw_ref, quote=True)}">{html.escape(display)}</a>'

    text = re.sub(r"!\[\[([^\]]+)\]\]", replace_embed, body)
    text = re.sub(r"\[\[([^\]]+)\]\]", replace_wikilink, text)
    text = re.sub(r"^>\s*\[![a-zA-Z0-9_-]+\][-+]?\s*(.*)$", r"> **\1**", text, flags=re.MULTILINE)
    return text


def scrub_svg_style_attr(value: str) -> str:
    kept = []
    for part in value.split(";"):
        decl = part.strip()
        if not decl:
            continue
        if SVG_UNSAFE_STYLE_RE.search(decl):
            continue
        kept.append(decl)
    return ";".join(kept)


def scrub_svg_style_text(css_text: str) -> str:
    if SVG_UNSAFE_CSS_RE.search(css_text):
        return ""
    for m in SVG_ANY_URL_RE.finditer(css_text):
        inner = m.group(1).strip().strip("'\"")
        if not re.fullmatch(r"#[a-zA-Z0-9_-]+", inner):
            return ""
    return css_text


def serialize_sanitized_svg_node(node, allowed_tags: dict[str, str], allow_fragment_url: bool) -> str:
    if isinstance(node, NavigableString):
        text = str(node)
        if not text:
            return ""
        return html.escape(text, quote=False)
    if not getattr(node, "name", None):
        return ""
    low_name = node.name.lower()
    if low_name in SVG_DROP_SUBTREE_TAGS:
        return ""
    canonical_tag = allowed_tags.get(low_name)
    if canonical_tag is None:
        return "".join(
            serialize_sanitized_svg_node(child, allowed_tags, allow_fragment_url)
            for child in node.children
        )
    if canonical_tag == "style":
        css = scrub_svg_style_text("".join(str(c) for c in node.children))
        if not css.strip():
            return ""
        return f"<style>{css}</style>"

    attrs_out = []
    for raw_k, raw_v in node.attrs.items():
        lk = raw_k.lower()
        if lk.startswith("on") or lk in ("href", "xlink:href"):
            continue
        canon_k = SVG_ALLOWED_ATTRS.get(lk)
        if canon_k is None:
            continue
        val = " ".join(str(x) for x in raw_v) if isinstance(raw_v, list) else str(raw_v)
        if canon_k == "xmlns":
            if val.strip() != "http://www.w3.org/2000/svg":
                continue
        elif canon_k == "style":
            val = scrub_svg_style_attr(val)
            if not val:
                continue
        elif lk in SVG_URL_REF_ATTRS and "url(" in val.lower():
            if not (allow_fragment_url and SVG_FRAGMENT_URL_RE.match(val.strip())):
                continue
        attrs_out.append(f'{canon_k}="{html.escape(val, quote=True)}"')

    attr_str = (" " + " ".join(attrs_out)) if attrs_out else ""
    children_html = "".join(
        serialize_sanitized_svg_node(child, allowed_tags, allow_fragment_url)
        for child in node.children
    )
    if children_html:
        return f"<{canonical_tag}{attr_str}>{children_html}</{canonical_tag}>"
    return f"<{canonical_tag}{attr_str}></{canonical_tag}>"


def sanitize_svg_element(svg_el, allow_style_tag: bool = False) -> str | None:
    if svg_el is None or (getattr(svg_el, "name", "") or "").lower() != "svg":
        return None
    allowed_tags = dict(SVG_ALLOWED_TAGS)
    if allow_style_tag:
        allowed_tags.update(SVG_STANDALONE_EXTRA_TAGS)
    cleaned = serialize_sanitized_svg_node(svg_el, allowed_tags, allow_fragment_url=allow_style_tag)
    if not cleaned.startswith("<svg"):
        return None
    return cleaned


def sanitize_svg_bytes(data: bytes) -> bytes | None:
    try:
        raw = data.decode("utf-8", errors="ignore")
        soup = BeautifulSoup(raw, "xml")
        svg = soup.find("svg")
        if svg is None:
            soup = BeautifulSoup(raw, "html.parser")
            svg = soup.find("svg")
        cleaned = sanitize_svg_element(svg, allow_style_tag=True)
        if not cleaned:
            return None
        return cleaned.encode("utf-8")
    except Exception:
        return None


def resolve_local_image(src: str, doc_dir: Path, base_roots: list[Path]) -> Path | None:
    cleaned = unquote(src.split("?", 1)[0].split("#", 1)[0]).strip()
    if not cleaned or re.match(r"^(?:data|https?|mailto):", cleaned, flags=re.IGNORECASE):
        return None
    candidates = [(doc_dir / cleaned).resolve()]
    rel_name = Path(cleaned).name
    for root in base_roots:
        if not root.exists():
            continue
        candidates.append((root / cleaned.lstrip("/")).resolve())
        if rel_name:
            for found in root.rglob(rel_name):
                candidates.append(found.resolve())
                break
    for cand in candidates:
        if cand.is_file() and cand.suffix.lower() in IMAGE_EXTS:
            if any(cand.is_relative_to(r) for r in base_roots if r.exists()):
                return cand
    return None


def export_media_file(target: Path, media_dir: Path, media_state: dict) -> str | None:
    resolved = target.resolve()
    cached = media_state["by_path"].get(resolved)
    if cached:
        return cached
    ext = resolved.suffix.lower()
    idx = media_state["next_id"]
    if ext == ".svg":
        sanitized = sanitize_svg_bytes(resolved.read_bytes())
        if not sanitized:
            return None
        filename = f"img-{idx}.svg"
        (media_dir / filename).write_bytes(sanitized)
    elif ext == ".gif":
        filename = f"img-{idx}.gif"
        (media_dir / filename).write_bytes(resolved.read_bytes())
    else:
        try:
            with Image.open(resolved) as im:
                im = ImageOps.exif_transpose(im)
                if im.width > MAX_MEDIA_WIDTH:
                    new_h = max(1, round(im.height * (MAX_MEDIA_WIDTH / im.width)))
                    im = im.resize((MAX_MEDIA_WIDTH, new_h), Image.Resampling.LANCZOS)
                if im.mode not in ("RGB", "RGBA"):
                    im = im.convert("RGBA" if "A" in im.getbands() or "transparency" in im.info else "RGB")
                filename = f"img-{idx}.webp"
                im.save(media_dir / filename, format="WEBP", quality=84, method=4)
        except Exception:
            return None
    media_state["next_id"] = idx + 1
    media_state["by_path"][resolved] = filename
    return filename


def extract_mermaid_svgs(article) -> dict[str, str]:
    slots: dict[str, str] = {}
    for div in list(article.select("div.mermaid.pele-rendered")):
        if div.parent is None:
            continue
        svg = div.find("svg")
        if svg is None:
            continue
        sanitized = sanitize_svg_element(svg, allow_style_tag=False)
        if not sanitized:
            continue
        slot_id = len(slots)
        token = f"{MERMAID_SLOT_PREFIX}{slot_id}{MERMAID_SLOT_SUFFIX}"
        slots[token] = f'<figure class="mermaid-figure">{sanitized}</figure>'
        div.replace_with(NavigableString(token))
    return slots


def externalize_images(article, doc_dir: Path, base_roots: list[Path], media_dir: Path, media_state: dict) -> tuple[int, int]:
    exported = 0
    dropped = 0
    for img in list(article.find_all("img")):
        src = img.get("src", "")
        target = resolve_local_image(src, doc_dir, base_roots)
        if not target:
            img.replace_with(img.get("alt") or "[Görsel bu pakete dahil değil]")
            dropped += 1
            continue
        filename = export_media_file(target, media_dir, media_state)
        if not filename:
            img.replace_with(img.get("alt") or "[Görsel bu pakete dahil değil]")
            dropped += 1
            continue
        alt = img.get("alt") or ""
        img.attrs = {
            "src": f"/api/study/media/{filename}",
            "alt": alt,
            "loading": "lazy",
            "decoding": "async",
        }
        exported += 1
    return exported, dropped


def strip_empty_heading_anchors(article) -> None:
    for a in list(article.find_all("a")):
        href = (a.get("href") or "").strip()
        if href.startswith("#") and not a.get_text(strip=True):
            a.decompose()


def prepare_article(article) -> dict[str, str]:
    mermaid_slots = extract_mermaid_svgs(article)
    for el in article.find_all(STRIP_TAGS):
        el.decompose()
    strip_empty_heading_anchors(article)
    return mermaid_slots


def parse_quartz_article(html_path: Path):
    doc = BeautifulSoup(html_path.read_text(encoding="utf-8", errors="replace"), "html.parser")
    article = doc.find("article")
    if not article:
        return None
    doc_title = doc.title.get_text(" ", strip=True) if doc.title else ""
    mermaid_slots = prepare_article(article)
    return doc_title, article, mermaid_slots


def parse_markdown_article(body: str):
    pre = preprocess_markdown(body)
    rendered = markdown.markdown(
        pre,
        extensions=["tables", "fenced_code", "sane_lists"],
        output_format="html5",
    )
    wrapper = BeautifulSoup(f"<article>{rendered}</article>", "html.parser")
    article = wrapper.find("article")
    mermaid_slots = prepare_article(article)
    return article, mermaid_slots


def normalize_heading_text(text: str) -> str:
    t = re.sub(r"\s+", " ", text).strip()
    t = re.sub(r"^\d+(?:\.\d+)*\s*[.)]\s*", "", t).strip()
    t = re.sub(r"\[\[[^\]|]*\|([^\]]+)\]\]", r"\1", t)
    t = re.sub(r"\[\[([^\]]+)\]\]", r"\1", t)
    return t.strip(" -–—:")


def pick_body_heading(article_soup) -> str:
    headings = [
        (el.name, re.sub(r"\s+", " ", el.get_text(" ", strip=True)).strip())
        for el in article_soup.find_all(["h1", "h2", "h3"])
    ]
    start_idx = 0
    for idx, (_, txt) in enumerate(headings):
        if turkish_lower(normalize_heading_text(txt)) in LECTURE_START_MARKERS:
            start_idx = idx + 1
            break
    for _, txt in headings[start_idx:]:
        norm = normalize_heading_text(txt)
        low = turkish_lower(norm)
        if not norm or low in BOILERPLATE_HEADINGS or len(norm) < 3:
            continue
        return norm
    for _, txt in headings:
        norm = normalize_heading_text(txt)
        low = turkish_lower(norm)
        if not norm or low in BOILERPLATE_HEADINGS or len(norm) < 3:
            continue
        return norm
    return ""


def is_slug_or_generic(title: str, course_name: str) -> bool:
    t = title.strip()
    if not t:
        return True
    if re.fullmatch(r"[a-z0-9][a-z0-9_-]*", t, flags=re.IGNORECASE):
        return True
    low = turkish_lower(t)
    course_low = turkish_lower(course_name)
    generic_pattern = re.compile(
        r"^(?:" + re.escape(course_low) + r"(?:\s+ve\s+tasarımı)?\s*[-–—:]\s*)?"
        r"(?:\d+\.?\s*(?:ders|hafta|ünite|unit|bölüm)|(?:ders|hafta|ünite|unit|bölüm)\s*\d+)\s*$",
        flags=re.IGNORECASE,
    )
    return bool(generic_pattern.match(low))


def derive_order(stem: str, raw_title: str) -> int:
    m = re.match(r"^(\d+)\s*[-–—:.]\s*", raw_title.strip())
    if m:
        return int(m.group(1))
    m = re.match(r"^(?:ders|hafta|bölüm)\s*(\d+)\s*[-–—:.]?\s*", raw_title.strip(), flags=re.IGNORECASE)
    if m:
        return int(m.group(1))
    nums = re.findall(r"\d+", stem)
    if nums:
        return int(nums[-1])
    return 999


def clean_note_title(raw_title: str, course_name: str, stem: str, article_soup) -> tuple[int, str, str]:
    title = re.sub(r"\s*\|\s*(?:Noetic|Quartz|YBS).*$", "", raw_title or "", flags=re.IGNORECASE).strip()
    title = re.sub(r"\s+", " ", title).strip()
    order = derive_order(stem, title)

    if is_slug_or_generic(title, course_name):
        body_heading = pick_body_heading(article_soup)
        if body_heading:
            title = body_heading
        else:
            title = "Giriş" if order == 1 else f"Ders Notu {order}"
    else:
        title = re.sub(r"^\d+\s*[-–—.]\s*", "", title).strip()
        title = re.sub(r"^(?:ders|hafta)\s*\d+\s*[:\-–—.]\s*", "", title, flags=re.IGNORECASE).strip()
        title = re.sub(r"^(Unit\s+\d+)\s*[-–—]\s*", r"\1: ", title, flags=re.IGNORECASE).strip()

    if not title:
        title = "Giriş" if order == 1 else f"Ders Notu {order}"
    return order, f"{order} — {title}", title


def clean_ref_title(raw_title: str, html_path: Path, article_soup) -> str:
    title = re.sub(r"\s*\|\s*(?:Noetic|Quartz|YBS).*$", "", raw_title or "", flags=re.IGNORECASE).strip()
    title = re.sub(r"\s+", " ", title).strip()
    if not title or turkish_lower(title) in {"index", "klasör"}:
        heading = article_soup.find(["h1", "h2"])
        title = heading.get_text(" ", strip=True) if heading else html_path.stem
    if title.lower().startswith("kavram-") and len(title) > 7:
        title = title[7:]
    if " " not in title and ("-" in title or "_" in title):
        title = re.sub(r"[-_]+", " ", title).strip()
    if title:
        title = turkish_cap_first(title)
    return title or turkish_cap_first(html_path.stem)


def format_ref_source(html_path: Path, site_root: Path) -> str:
    try:
        rel = html_path.resolve().relative_to(site_root)
    except ValueError:
        return "Referans"
    parts = list(rel.parent.parts)
    if parts and parts[0] == "Depo" and len(parts) > 1:
        parts = parts[1:]
    if not parts:
        return "Noetic"
    return " / ".join(parts)


def ref_sort_priority(path: Path, site_root: Path) -> tuple[int, int, str]:
    try:
        rel = path.relative_to(site_root).as_posix()
    except ValueError:
        rel = path.as_posix()
    if rel.startswith("Depo/Kavramlar/"):
        rank = 0
    elif rel.startswith("Depo/Eskiler/"):
        rank = 1
    elif rel.startswith("1-ders-notlari/"):
        rank = 2
    else:
        rank = 3
    return (rank, len(rel), turkish_lower(rel))


def build_public_index(site_root: Path) -> dict:
    by_exact_rel: dict[str, Path] = {}
    by_lower_rel: dict[str, Path] = {}
    by_ascii_rel: dict[str, Path] = {}
    by_stem: dict[str, list[Path]] = {}
    by_ascii_stem: dict[str, list[Path]] = {}

    if not site_root.exists():
        return {
            "by_exact_rel": by_exact_rel,
            "by_lower_rel": by_lower_rel,
            "by_ascii_rel": by_ascii_rel,
            "by_stem": by_stem,
            "by_ascii_stem": by_ascii_stem,
        }

    for p in sorted(site_root.rglob("*.html")):
        rel = p.relative_to(site_root)
        if rel.parts and rel.parts[0] == "static":
            continue
        resolved = p.resolve()
        rel_posix = rel.as_posix()
        rel_no_ext = unquote(rel_posix[:-5])
        keys = [rel_no_ext]
        if rel_no_ext.endswith("/index"):
            keys.append(rel_no_ext[:-6])
        for key in keys:
            if key not in by_exact_rel:
                by_exact_rel[key] = resolved
            low_key = turkish_lower(key)
            if low_key not in by_lower_rel:
                by_lower_rel[low_key] = resolved
            ascii_key = "/".join(tr_ascii_slug(seg) for seg in key.split("/") if seg)
            if ascii_key and ascii_key not in by_ascii_rel:
                by_ascii_rel[ascii_key] = resolved
        if p.stem.lower() != "index":
            stem_key = turkish_lower(unquote(p.stem))
            by_stem.setdefault(stem_key, []).append(resolved)
            astem_key = tr_ascii_slug(unquote(p.stem))
            if astem_key:
                by_ascii_stem.setdefault(astem_key, []).append(resolved)

    for bucket in (by_stem, by_ascii_stem):
        for paths in bucket.values():
            paths.sort(key=lambda cand: ref_sort_priority(cand, site_root))

    return {
        "by_exact_rel": by_exact_rel,
        "by_lower_rel": by_lower_rel,
        "by_ascii_rel": by_ascii_rel,
        "by_stem": by_stem,
        "by_ascii_stem": by_ascii_stem,
    }


def export_ref_page(html_path: Path, refs_dir: Path, site_root: Path, ref_cache: dict[Path, tuple[str, str] | None], refs_index: dict[str, str]) -> tuple[str, str] | None:
    resolved = html_path.resolve()
    if resolved in ref_cache:
        return ref_cache[resolved]

    doc = BeautifulSoup(resolved.read_text(encoding="utf-8", errors="replace"), "html.parser")
    article = doc.find("article")
    if not article:
        ref_cache[resolved] = None
        return None

    for el in article.find_all(STRIP_TAGS):
        el.decompose()
    strip_empty_heading_anchors(article)
    for img in list(article.find_all("img")):
        src = (img.get("src") or "").strip()
        if src.startswith("data:") and len(src) <= 4096:
            img.decompose()
        else:
            alt = (img.get("alt") or "").strip()
            if alt:
                img.replace_with(alt)
            else:
                img.decompose()
    for link in list(article.find_all("a")):
        link.unwrap()

    cleaned = bleach.clean(
        str(article),
        tags=REF_ALLOWED_TAGS,
        attributes=REF_ALLOWED_ATTRS,
        protocols=set(),
        strip=True,
    )
    plain_text = BeautifulSoup(cleaned, "html.parser").get_text(" ", strip=True)
    if not plain_text:
        ref_cache[resolved] = None
        return None

    raw_title = doc.title.get_text(" ", strip=True) if doc.title else ""
    title = clean_ref_title(raw_title, resolved, article)
    source = format_ref_source(resolved, site_root)
    ref_id = f"ref-{len(refs_index)}"
    refs_index[ref_id] = title
    (refs_dir / f"{ref_id}.json").write_text(
        json.dumps({"title": title, "html": cleaned, "source": source}, ensure_ascii=False),
        encoding="utf-8",
    )
    ref_cache[resolved] = (ref_id, title)
    return ref_cache[resolved]


def build_note_lookup(entries: list[dict]) -> dict:
    by_html: dict[Path, dict] = {}
    by_md: dict[Path, dict] = {}
    by_rel: dict[str, list[dict]] = {}
    by_stem: dict[str, list[dict]] = {}
    by_title: dict[str, list[dict]] = {}

    for entry in entries:
        by_html[entry["html_path"].resolve()] = entry
        by_md[entry["md_path"].resolve()] = entry

        rel_no_ext = entry["rel"].with_suffix("").as_posix()
        rel_variants = {
            turkish_lower(rel_no_ext),
            turkish_lower(f"0-ybs-notlari/{rel_no_ext}"),
            "/".join(tr_ascii_slug(seg) for seg in rel_no_ext.split("/")),
            "/".join(tr_ascii_slug(seg) for seg in f"0-ybs-notlari/{rel_no_ext}".split("/")),
        }
        for rv in rel_variants:
            by_rel.setdefault(rv, []).append(entry)

        stem_raw = entry["md_path"].stem
        for sk in (turkish_lower(stem_raw), tr_ascii_slug(stem_raw)):
            if sk:
                by_stem.setdefault(sk, []).append(entry)

        for title_candidate in (entry["raw_title"], entry["short_title"], entry["title"]):
            if not title_candidate:
                continue
            for strip_num in (False, True):
                for tk in (
                    norm_slug(title_candidate, strip_leading_num=strip_num),
                    tr_ascii_slug(title_candidate, strip_leading_num=strip_num),
                ):
                    if tk:
                        by_title.setdefault(tk, []).append(entry)

    return {
        "by_html": by_html,
        "by_md": by_md,
        "by_rel": by_rel,
        "by_stem": by_stem,
        "by_title": by_title,
    }


def pick_preferred_entry(candidates: list[dict], current_folder: str) -> dict | None:
    if not candidates:
        return None
    same_folder = [c for c in candidates if c["folder"] == current_folder]
    if same_folder:
        return same_folder[0]
    return candidates[0]


def resolve_internal_target(
    raw_path: str,
    current_entry: dict,
    note_lookup: dict,
    public_index: dict,
    public_ybs_root: Path,
    site_root: Path,
) -> tuple[str, object] | None:
    cleaned = unquote(raw_path).strip()
    if not cleaned:
        return None
    if cleaned.lower().endswith(".html"):
        cleaned = cleaned[:-5]
    elif cleaned.lower().endswith(".md"):
        cleaned = cleaned[:-3]
    cleaned = cleaned.rstrip("/")
    if not cleaned:
        return None

    rel_base = current_entry["html_path"].parent if current_entry["html_path"].is_file() else (PUBLIC_ROOT / current_entry["rel"].parent)
    resolved_dir = (rel_base / cleaned).resolve()
    direct_candidates = [Path(str(resolved_dir) + ".html"), resolved_dir / "index.html"]
    for cand in direct_candidates:
        if cand.is_file():
            if cand in note_lookup["by_html"]:
                return ("note", note_lookup["by_html"][cand])
            if not cand.is_relative_to(public_ybs_root):
                return ("ref", cand)
            return None

    stripped = cleaned.lstrip("./")
    while stripped.startswith("../"):
        stripped = stripped[3:]
    low_stripped = turkish_lower(stripped)
    ascii_stripped = "/".join(tr_ascii_slug(seg) for seg in stripped.split("/") if seg)

    if "/" in stripped:
        for key in (low_stripped, ascii_stripped):
            if key in note_lookup["by_rel"]:
                picked = pick_preferred_entry(note_lookup["by_rel"][key], current_entry["folder"])
                if picked:
                    return ("note", picked)
        for key_map, key in ((public_index["by_exact_rel"], stripped), (public_index["by_lower_rel"], low_stripped), (public_index["by_ascii_rel"], ascii_stripped)):
            cand = key_map.get(key)
            if cand:
                if cand in note_lookup["by_html"]:
                    return ("note", note_lookup["by_html"][cand])
                if not cand.is_relative_to(public_ybs_root):
                    return ("ref", cand)
                return None

    base_name = Path(cleaned).name
    stem_low = turkish_lower(base_name)
    stem_norm = norm_slug(base_name)
    stem_norm_nonum = norm_slug(base_name, strip_leading_num=True)
    stem_ascii = tr_ascii_slug(base_name)
    stem_ascii_nonum = tr_ascii_slug(base_name, strip_leading_num=True)

    for sk in (stem_low, stem_ascii):
        if sk in note_lookup["by_stem"]:
            picked = pick_preferred_entry(note_lookup["by_stem"][sk], current_entry["folder"])
            if picked:
                return ("note", picked)

    for tk in (stem_norm, stem_ascii, stem_norm_nonum, stem_ascii_nonum):
        if tk and tk in note_lookup["by_title"]:
            picked = pick_preferred_entry(note_lookup["by_title"][tk], current_entry["folder"])
            if picked:
                return ("note", picked)

    for bucket, key in ((public_index["by_stem"], stem_low), (public_index["by_ascii_stem"], stem_ascii)):
        hits = bucket.get(key)
        if not hits:
            continue
        non_ybs = [h for h in hits if not h.is_relative_to(public_ybs_root)]
        if non_ybs:
            non_ybs.sort(key=lambda cand: ref_sort_priority(cand, site_root))
            return ("ref", non_ybs[0])
        for h in hits:
            if h in note_lookup["by_html"]:
                return ("note", note_lookup["by_html"][h])

    return None


def rewrite_links_and_sanitize(
    entry: dict,
    note_lookup: dict,
    public_index: dict,
    refs_dir: Path,
    ref_cache: dict,
    refs_index: dict[str, str],
    stats: dict,
) -> str:
    article = entry["article"]
    for a in list(article.find_all("a")):
        href = (a.get("href") or "").strip()
        classes = set(a.get("class") or [])
        text_content = a.get_text(" ", strip=True)

        if not href:
            a.unwrap()
            continue

        if EXTERNAL_SCHEME_RE.match(href) or ("external" in classes and "internal" not in classes):
            a.unwrap()
            continue

        if href.startswith("#"):
            anchor = unquote(href[1:]).strip()
            if not text_content:
                a.decompose()
                continue
            if not anchor:
                a.unwrap()
                stats["dead_links"] += 1
                continue
            a.attrs = {
                "class": ["wikilink"],
                "role": "button",
                "data-ref-kind": "note",
                "data-ref-id": entry["id"],
                "data-ref-title": entry["title"],
                "data-ref-anchor": anchor,
            }
            stats["note_links"] += 1
            stats["total_wikilinks"] += 1
            continue

        if not text_content:
            a.decompose()
            continue

        if "#" in href:
            raw_path, raw_anchor = href.split("#", 1)
            anchor = unquote(raw_anchor).strip()
        else:
            raw_path, anchor = href, ""

        target = resolve_internal_target(
            raw_path,
            entry,
            note_lookup,
            public_index,
            PUBLIC_ROOT,
            SITE_PUBLIC_ROOT,
        )
        if target is None:
            a.unwrap()
            stats["dead_links"] += 1
            continue

        kind, payload = target
        if kind == "note":
            if payload["id"] == entry["id"] and not anchor:
                a.unwrap()
                stats["dead_links"] += 1
                continue
            new_attrs = {
                "class": ["wikilink"],
                "role": "button",
                "data-ref-kind": "note",
                "data-ref-id": payload["id"],
                "data-ref-title": payload["title"],
            }
            if anchor:
                new_attrs["data-ref-anchor"] = anchor
            a.attrs = new_attrs
            stats["note_links"] += 1
            stats["total_wikilinks"] += 1
            continue

        exported = export_ref_page(payload, refs_dir, SITE_PUBLIC_ROOT, ref_cache, refs_index)
        if exported is None:
            a.unwrap()
            stats["dead_links"] += 1
            continue
        ref_id, ref_title = exported
        new_attrs = {
            "class": ["wikilink"],
            "role": "button",
            "data-ref-kind": "ref",
            "data-ref-id": ref_id,
            "data-ref-title": ref_title,
        }
        if anchor:
            new_attrs["data-ref-anchor"] = anchor
        a.attrs = new_attrs
        stats["ref_links"] += 1
        stats["total_wikilinks"] += 1

    cleaned = bleach.clean(
        str(article),
        tags=ALLOWED_TAGS,
        attributes=ALLOWED_ATTRS,
        protocols={"http", "https"},
        strip=True,
    )
    for token, figure_html in entry["mermaid_slots"].items():
        if token in cleaned:
            cleaned = cleaned.replace(token, figure_html, 1)
    return cleaned


def main():
    OUT_ROOT.mkdir(parents=True, exist_ok=True)
    refs_dir = OUT_ROOT / "refs"
    refs_dir.mkdir(parents=True, exist_ok=True)
    media_dir = OUT_ROOT / "media"
    media_dir.mkdir(parents=True, exist_ok=True)
    for stale in OUT_ROOT.glob("note-*.json"):
        if re.fullmatch(r"note-\d+\.json", stale.name):
            stale.unlink()
    for stale in refs_dir.glob("ref-*.json"):
        stale.unlink()
    for stale in media_dir.iterdir():
        if stale.is_file() or stale.is_symlink():
            stale.unlink()

    base_roots = [CONTENT_ROOT, PUBLIC_ROOT]
    public_index = build_public_index(SITE_PUBLIC_ROOT)
    media_state: dict = {"next_id": 0, "by_path": {}}

    entries = []
    from_quartz = []
    from_md_newer = []
    from_md_missing = []
    skipped_drafts = []
    total_exported_imgs = 0
    total_dropped_imgs = 0
    total_mermaid = 0

    for md_path in sorted(CONTENT_ROOT.rglob("*.md")):
        rel = md_path.relative_to(CONTENT_ROOT)
        if ".ua" in rel.parts or rel.name.lower() == "index.md":
            continue
        if len(rel.parts) < 2:
            continue

        raw_md = md_path.read_text(encoding="utf-8", errors="replace")
        fm, body = split_frontmatter(raw_md)
        if fm.get("draft") is True or not body.strip():
            skipped_drafts.append(str(rel))
            continue

        folder = rel.parts[0]
        course_rank, course_name = clean_course_info(folder)
        fm_title = str(fm.get("title") or "").strip()
        html_path = (PUBLIC_ROOT / rel.with_suffix(".html")).resolve()

        use_quartz = html_path.is_file() and html_path.stat().st_mtime >= md_path.stat().st_mtime
        doc_title = ""
        article = None
        mermaid_slots: dict[str, str] = {}

        if use_quartz:
            parsed = parse_quartz_article(html_path)
            if parsed is not None:
                doc_title, article, mermaid_slots = parsed
                from_quartz.append(str(rel))
            else:
                use_quartz = False

        if not use_quartz:
            article, mermaid_slots = parse_markdown_article(body)
            if html_path.is_file():
                from_md_newer.append(str(rel))
            else:
                from_md_missing.append(str(rel))

        total_mermaid += len(mermaid_slots)
        raw_title = fm_title or doc_title
        order, final_title, short_title = clean_note_title(raw_title, course_name, md_path.stem, article)
        entries.append(
            {
                "course_rank": course_rank,
                "course": course_name,
                "folder": folder,
                "order": order,
                "title": final_title,
                "short_title": short_title,
                "raw_title": re.sub(r"\s*\|\s*(?:Noetic|Quartz|YBS).*$", "", raw_title or "", flags=re.IGNORECASE).strip(),
                "article": article,
                "mermaid_slots": mermaid_slots,
                "doc_dir": html_path.parent if use_quartz else md_path.parent,
                "rel": rel,
                "md_path": md_path.resolve(),
                "html_path": html_path,
                "source": str(rel),
            }
        )

    entries.sort(key=lambda e: (e["course_rank"], turkish_lower(e["course"]), e["order"], turkish_lower(e["title"])))

    for idx, entry in enumerate(entries):
        entry["id"] = f"note-{idx}"

    note_lookup = build_note_lookup(entries)
    ref_cache: dict[Path, tuple[str, str] | None] = {}
    refs_index: dict[str, str] = {}
    stats = {
        "total_wikilinks": 0,
        "note_links": 0,
        "ref_links": 0,
        "dead_links": 0,
    }

    catalog = []
    for entry in entries:
        exported, dropped = externalize_images(entry["article"], entry["doc_dir"], base_roots, media_dir, media_state)
        total_exported_imgs += exported
        total_dropped_imgs += dropped
        cleaned_html = rewrite_links_and_sanitize(
            entry,
            note_lookup,
            public_index,
            refs_dir,
            ref_cache,
            refs_index,
            stats,
        )
        note_id = entry["id"]
        (OUT_ROOT / f"{note_id}.json").write_text(
            json.dumps({"title": entry["title"], "html": cleaned_html}, ensure_ascii=False),
            encoding="utf-8",
        )
        catalog.append(
            {
                "id": note_id,
                "course": entry["course"],
                "title": entry["title"],
                "order": entry["order"],
            }
        )

    (OUT_ROOT / "catalog.json").write_text(
        json.dumps(catalog, ensure_ascii=False, indent=2),
        encoding="utf-8",
    )
    (OUT_ROOT / "refs-index.json").write_text(
        json.dumps(refs_index, ensure_ascii=False, indent=2),
        encoding="utf-8",
    )

    ref_files = list(refs_dir.glob("ref-*.json"))
    ref_total_bytes = sum(f.stat().st_size for f in ref_files)
    ref_total_mb = ref_total_bytes / (1024 * 1024)
    media_files = list(media_dir.iterdir())
    media_total_bytes = sum(f.stat().st_size for f in media_files if f.is_file())
    media_total_mb = media_total_bytes / (1024 * 1024)

    courses = {}
    for c in catalog:
        courses[c["course"]] = courses.get(c["course"], 0) + 1

    print(f"Exported {len(catalog)} notes across {len(courses)} courses -> {OUT_ROOT}")
    print(f"Sources: quartz={len(from_quartz)}, md_newer={len(from_md_newer)}, md_missing={len(from_md_missing)}, skipped_draft_or_empty={len(skipped_drafts)}")
    print(f"Mermaid SVGs: {total_mermaid}")
    print(f"Images: exported={total_exported_imgs}, dropped={total_dropped_imgs}")
    print(f"Media: files={len(media_files)}, size={media_total_bytes} bytes ({media_total_mb:.2f} MB)")
    print(
        f"Wikilinks: total={stats['total_wikilinks']}, note={stats['note_links']}, "
        f"ref={stats['ref_links']}, dead_unwrapped={stats['dead_links']}"
    )
    print(f"Refs: count={len(ref_files)}, size={ref_total_bytes} bytes ({ref_total_mb:.2f} MB)")
    if from_md_newer:
        print("Newer .md converted directly:", ", ".join(from_md_newer))
    if from_md_missing:
        print("Missing public .html converted from .md:", ", ".join(from_md_missing))
    if skipped_drafts:
        print("Skipped drafts/empty:", ", ".join(skipped_drafts))
    for course, count in courses.items():
        print(f"  - {course}: {count} notes")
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
