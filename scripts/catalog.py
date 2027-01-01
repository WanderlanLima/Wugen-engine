#!/usr/bin/env python3
"""The content catalogue the game shows (CATALOGUE, and the fighter and stage selects).

Whoever runs the project attaches files to a release whose tag starts with
`conteudo` (.zip .rar .7z .rgc .rgs, and .mp3 .ogg .wav .flac). This script
brings the release `catalogo` in line with them: every new file is converted
and tried by the engine (`rugen catalog-item`), its content files, portraits
and `catalog.json` go up, and what was taken off `conteudo` disappears.

Each kind has a release of its own (`SORTED`); fighters are on `conteudo`.
What was moved there may still lie on the old one: the copy is not read, and
nothing is converted again.

`universos.txt` on the same release sorts fighters into the groups of the
character select, one a line: `SMASH LEAGUE: Kaito, Ryo`. A fighter goes by its
file's name, its id or its shown name; a line starting with # is a note.

`segurados.txt` names files, one a line, that wait for their launch: they are
converted like the others and listed under `held`, which a game offers only
once its owner's panel says so (an older game does not know of them).

    catalog.py check                    exit 0: something to do, 3: nothing
    catalog.py sync  --rugen BIN --data DIR
    catalog.py local --rugen BIN --data DIR --files DIR --out DIR --base URL

`sync` needs gh, GH_TOKEN and GH_REPO. `local` builds the same thing from a
folder, to try it without GitHub.
"""
import argparse
import hashlib
import json
import os
import pathlib
import re
import shutil
import subprocess
import sys
import tempfile
import time
import zipfile

SOURCE = "conteudo"
OUTPUT = "catalogo"
# stages and songs, by what the tag starts with (`conteudo-musicas-2` too)
MODELS = "conteudo-mapas-3d"
SORTED = ("conteudo-mapas-2d", MODELS, "conteudo-musicas")
# GitHub takes 1000 files a release; some places stay free for catalog.json
# and for what is replaced. When one is full the next is made: catalogo-2...
# (never `conteudo...`: what the converter makes would be converted again)
ROOM = 990
VERSION = 1
ARCHIVES = {".zip", ".rar", ".7z", ".rgc", ".rgs"}
GROUPS = {"universos.txt", "universes.txt"}
HOLDS = "segurados.txt"
MUSIC = {".mp3", ".ogg", ".wav", ".flac"}
# a run ends by itself before the job's limit; the next one goes on
BUDGET = 4.5 * 3600
# raised when the converter takes files it used to refuse: they are tried again
CONVERTER = 2
# what one fighter may take (the biggest convert for minutes)
ONE = 40 * 60
# publish what is ready every so many files
BATCH = 15
# versions replaced before the catalogue kept track (23/12/2026)
REPLACED = {
    "char/Bo-Bobo": ["aae79dc8"],
    "char/Inumaki": ["99e58ac7"],
    "char/JinMori": ["4cf43104"],
    "char/Juuzou": ["7d2578fa"],
    "char/Kid": ["2b27a7ef"],
    "char/Knuckles": ["7e2a273d"],
    "char/Mario": ["b41aa39d"],
    "char/MasterHand": ["c4f1e18a"],
    "char/Moria": ["83b757ec"],
    "char/Neuro": ["d65b8232"],
    "char/Raffina": ["aa4a6eaf"],
    "char/Super17": ["79999063"],
}
# how many old versions of one file are remembered
OLD = 20
NOTES = """Anexe aqui os personagens, cenários e músicas que o jogo oferece para baixar.

Aceita `.zip`, `.rar`, `.7z`, `.rgc`, `.rgs`, `.mp3`, `.ogg`, `.wav` e `.flac`. Toque em **Edit**, \
arraste os arquivos e salve com **Update release**. O catálogo é refeito em seguida.

Para separar os personagens por universo, anexe um `universos.txt` com uma linha para cada: \
`SMASH LEAGUE: Kaito, Ryo`.

Mapas e músicas têm releases próprios: `conteudo-mapas-2d`, `conteudo-mapas-3d` e `conteudo-musicas`.

Um release aceita até 1000 arquivos de até 2 GB. O Modo Adm do jogo cria o próximo sozinho; à mão, crie outro com a tag `conteudo-2`.
"""


def empty():
    return {"version": VERSION, "items": [], "packs": [], "sources": {}, "failed": [], "converter": CONVERTER}


def stem_id(name):
    s = re.sub(r"[^A-Za-z0-9-]+", "_", pathlib.Path(name).stem).strip("_")
    return s[:60] or "content"


def title(name):
    """GitHub turns the spaces of a file name into dots."""
    return re.sub(r"[._]+", " ", pathlib.Path(name).stem).strip()


def sha256(path):
    h = hashlib.sha256()
    with open(path, "rb") as f:
        while b := f.read(1 << 20):
            h.update(b)
    return h.hexdigest()


def key(asset):
    """Changes when the file is replaced under the same name."""
    return f"{asset['id']}:{asset['size']}"


def wanted(asset):
    return pathlib.Path(asset["name"]).suffix.lower() in ARCHIVES | MUSIC


def todo(catalog, assets):
    now = {key(a) for a in assets if wanted(a)}
    return [a for a in assets if wanted(a) and key(a) not in catalog["sources"]], [
        k for k in catalog["sources"] if k not in now
    ]


def one_each(assets):
    """(assets, {key of a copy: the asset it is a copy of}): the same file
    under the same name on a release of `SORTED` and on another counts once.
    By its bytes too: a fighter and a stage may share a name."""
    same = lambda a: (a["name"].lower(), a.get("digest"))
    home = lambda a: a.get("tag", "").startswith(SORTED)
    there = {same(a): a for a in assets if a.get("digest") and wanted(a) and home(a)}
    copies = {key(a): there[same(a)] for a in assets if not home(a) and same(a) in there}
    return [a for a in assets if key(a) not in copies], copies


def rehome(catalog, assets, copies):
    """What came from a file that moved now comes from where it is. True when
    something changed."""
    moved = False
    for old, asset in copies.items():
        new = key(asset)
        if old not in catalog["sources"] or any(i["source"] == new for i in catalog["items"]):
            continue
        moved = True
        catalog["failed"] = [f for f in catalog["failed"] if f["source"] != new]
        catalog["sources"][new] = catalog["sources"].pop(old)
        for x in catalog["items"] + catalog["failed"]:
            if x["source"] == old:
                x["source"] = new
                if x.get("kind") == "music":
                    x["url"] = asset["url"]
    # (what was converted before the engine said it itself)
    models = {key(a) for a in assets if a.get("tag", "").startswith(MODELS)}
    for i in catalog["items"]:
        if i["kind"] == "stage" and "model" not in i and i["source"] in models:
            i["model"] = moved = True
    return moved


def group_lists(assets):
    return [a for a in assets if a["name"].lower() in GROUPS]


def hold_lists(assets):
    return [a for a in assets if a["name"].lower() == HOLDS]


def list_keys(assets):
    return sorted(map(key, group_lists(assets) + hold_lists(assets)))


def lists_moved(catalog, assets):
    return list_keys(assets) != catalog.get("lists", [])


def read_holds(texts):
    """The files that wait for their launch, by name without the ending."""
    lines = [l.strip() for t in texts for l in t.lstrip("\ufeff").splitlines()]
    return sorted({plain(l) for l in lines if l and not l.startswith("#")} - {""})


def whole(catalog):
    """As it was published, with what waits back among the others."""
    catalog["items"] += catalog.pop("held", [])
    return catalog


def set_apart(catalog):
    """What waits, out of the items every game offers."""
    names, out = set(catalog.get("holds", [])), dict(catalog)
    waits = lambda i: plain(pathlib.Path(catalog["sources"].get(i["source"], "")).stem) in names
    out["held"] = [i for i in catalog["items"] if waits(i)]
    out["items"] = [i for i in catalog["items"] if not waits(i)]
    return out


def plain(name):
    """"Zero (MMZ)" and "zero_mmz" are the same fighter, as in the game."""
    return "".join(c for c in name if c.isalnum()).lower()


def read_groups(text):
    """([{name, chars}], [lines not understood])"""
    out, bad = {}, []
    for line in text.lstrip("\ufeff").splitlines():
        line = line.strip()
        if not line or line.startswith("#"):
            continue
        name, colon, chars = line.partition(":")
        name = " ".join(name.split()).upper()[:40]
        chars = [c.strip() for c in re.split("[,;]", chars) if c.strip()]
        if not colon or not name or not chars:
            bad.append(line[:80])
            continue
        out.setdefault(name, []).extend(chars)
    return [{"name": n, "chars": c} for n, c in out.items()], bad


def apply_groups(catalog, texts, keys):
    """Put the lists in the catalogue, every fighter by the id the game knows."""
    ids = {}
    for i in catalog["items"]:
        if i["kind"] == "char":
            source = pathlib.Path(catalog["sources"].get(i["source"], "")).stem
            for n in {plain(i["id"]), plain(i["name"]), plain(source)} - {""}:
                ids.setdefault(n, []).append(i["id"])
    groups, notes = [], []
    for text in texts:
        got, bad = read_groups(text)
        groups += got
        notes += [f"linha não entendida: {b}" for b in bad]
    for g in groups:
        found = []
        for c in g["chars"]:
            if plain(c) not in ids:
                notes.append(f"{g['name']}: {c} não está no catálogo")
            found += ids.get(plain(c), [c])
        g["chars"] = sorted(set(found), key=found.index)
    catalog["universes"], catalog["lists"], catalog["notes"] = groups, sorted(keys), notes


def convert(asset, path, work, rugen, data):
    """(items, failures) of one file."""
    ext = path.suffix.lower()
    if ext in MUSIC:
        return [
            {
                "kind": "music",
                "id": stem_id(asset["name"]),
                "name": title(asset["name"]),
                "author": "",
                "file": asset["name"],
                "url": asset["url"],
                "size": path.stat().st_size,
                "sha256": sha256(path),
                "face": None,
            }
        ], []
    cmd = [rugen, "catalog-item", str(path), "--out", str(work), "--data", data]
    cmd += ["--id", stem_id(asset["name"])]
    try:
        r = subprocess.run(cmd, capture_output=True, text=True, timeout=ONE, errors="replace")
    except subprocess.TimeoutExpired:
        return [], [{"file": asset["name"], "error": "took too long"}]
    made = work / "item.json"
    if r.returncode != 0 or not made.is_file():
        why = [l for l in r.stderr.strip().splitlines() if l.strip()] or ["the engine stopped"]
        why = next((l for l in why if l.startswith("Error:")), why[-1])
        return [], [{"file": asset["name"], "error": why.removeprefix("Error: ")[:300]}]
    got = json.loads(made.read_text())
    fails = [
        {"file": asset["name"], "error": f"{f['id']}: {f['error']}"[:300]} for f in got["failed"]
    ]
    return got["items"], fails


def form_id(catalog, name):
    """`Kaito-2.zip`, sent beside `Kaito.zip`, is one more form of Kaito,
    whatever its folder is called: the id that shares its card in the game."""
    m = re.fullmatch(r"(.+)-(\d+)", pathlib.Path(name).stem)
    if not m:
        return None
    for i in catalog["items"]:
        source = pathlib.Path(catalog["sources"].get(i["source"], "")).stem
        if i["kind"] == "char" and plain(m[1]) in {plain(i["id"]), plain(source)}:
            return f"{i['id']}-{m[2]}"
    return None


def merge(catalog, asset, items, fails):
    """Add one file's items; a fighter that is there already is kept once."""
    k = key(asset)
    form = form_id(catalog, asset["name"])
    if form and [i["kind"] for i in items] == ["char"]:
        items[0]["id"] = form
    for it in items:
        same = next(
            (
                o
                for o in catalog["items"]
                if o["kind"] == it["kind"]
                and (
                    o["sha256"] == it["sha256"]
                    or (it.get("fingerprint") and o.get("fingerprint") == it["fingerprint"])
                )
            ),
            None,
        )
        if same:
            fails.append({"file": asset["name"], "error": f"{it['id']}: igual a {same['id']}"})
            continue
        ids = {o["id"].lower() for o in catalog["items"] if o["kind"] == it["kind"]}
        base, n = it["id"], 2
        while it["id"].lower() in ids:
            it["id"] = f"{base}-{n}"
            n += 1
        it["source"] = k
        catalog["items"].append(it)
    catalog["sources"][k] = asset["name"]
    for f in fails:
        f["source"] = k
    catalog["failed"] += fails


def drop(catalog, gone):
    """Forget files taken off the release; returns the content files to delete."""
    for i in catalog["items"]:
        if i["source"] in gone and i["kind"] != "music":
            old = catalog.setdefault("was", {}).setdefault(f"{i['kind']}/{i['id']}", [])
            old.append(i["sha256"][:8])
            del old[:-OLD]
    out = [i["file"] for i in catalog["items"] if i["source"] in gone and i["kind"] != "music"]
    catalog["items"] = [i for i in catalog["items"] if i["source"] not in gone]
    catalog["failed"] = [f for f in catalog["failed"] if f["source"] not in gone]
    for k in gone:
        del catalog["sources"][k]
    used = {i["face"]["pack"] for i in catalog["items"] if i.get("face")}
    out += [p["file"] for p in catalog["packs"] if p["file"] not in used]
    catalog["packs"] = [p for p in catalog["packs"] if p["file"] in used]
    return out


def forget_failures(catalog):
    """Files nothing came out of are tried again (a newer engine may take them)."""
    made = {i["source"] for i in catalog["items"]}
    for k in {f["source"] for f in catalog["failed"]} - made:
        catalog["sources"].pop(k, None)
        catalog["failed"] = [f for f in catalog["failed"] if f["source"] != k]


def art_pack(catalog, items, work, out):
    """The portraits of `items` as one zip: one download per batch, not per fighter."""
    faces = [i for i in items if i.get("face") and "pack" not in i["face"]]
    if not faces:
        return None
    tmp = out / "art.zip"
    with zipfile.ZipFile(tmp, "w", zipfile.ZIP_STORED) as z:
        for i in sorted(faces, key=lambda i: i["face"]["file"]):
            z.write(work / i["face"]["file"], i["face"]["file"])
    sha = sha256(tmp)
    path = out / f"art-{sha[:12]}.zip"
    tmp.rename(path)
    for i in faces:
        i["face"]["pack"] = path.name
    catalog["packs"].append({"file": path.name, "size": path.stat().st_size, "sha256": sha})
    return path


def name_old(catalog):
    """`was` of each item: the start of the SHA-256 of the versions it took
    the place of. The game offers the new one to who has one of those, and
    leaves alone a file it does not know. True when something moved."""
    moved = False
    for i in catalog["items"]:
        if i["kind"] == "music":
            continue
        k = f"{i['kind']}/{i['id']}"
        old = REPLACED.get(k, []) + catalog.get("was", {}).get(k, [])
        old = [h for h in dict.fromkeys(old) if h != i["sha256"][:8]]
        if old != i.get("was", []):
            moved = True
            i["was"] = old
    return moved


def finish(catalog):
    name_old(catalog)
    catalog["updated"] = int(time.time())
    catalog["items"].sort(key=lambda i: (i["kind"], i["name"].lower(), i["id"]))
    return json.dumps(set_apart(catalog), ensure_ascii=False, indent=1)


# ------------------------------------------------------------------- GitHub


def gh(*args, check=True):
    r = subprocess.run(["gh", *args], capture_output=True, text=True)
    if check and r.returncode != 0:
        raise SystemExit(f"gh {' '.join(args[:3])}: {r.stderr.strip()}")
    return r


def release(tag):
    r = gh("api", f"repos/{os.environ['GH_REPO']}/releases/tags/{tag}", check=False)
    return json.loads(r.stdout) if r.returncode == 0 else None


def outputs():
    """The releases the game downloads from, in order: {tag: names on it}."""
    repo = os.environ["GH_REPO"]
    r = gh("api", "--paginate", f"repos/{repo}/releases?per_page=100", "--jq", ".[] | {id, tag_name, draft}")
    out = {}
    for rel in map(json.loads, r.stdout.splitlines()):
        m = re.fullmatch(OUTPUT + r"(?:-(\d+))?", rel["tag_name"])
        if m and not rel["draft"]:
            n = gh("api", "--paginate", f"repos/{repo}/releases/{rel['id']}/assets?per_page=100", "--jq", ".[].name")
            out[int(m[1] or 1)] = (rel["tag_name"], set(n.stdout.splitlines()))
    return dict(out[k] for k in sorted(out))


def spread(held, names, room=ROOM):
    """{name: tag} for files to publish: over the one of that name, else the
    first release with room, else one more. `held` is brought up to date."""
    where = {}
    for name in names:
        tag = next((t for t, there in held.items() if name in there), None)
        tag = tag or next((t for t, there in held.items() if len(there) < room), None)
        if tag is None:
            n = 2
            while f"{OUTPUT}-{n}" in held:
                n += 1
            tag = f"{OUTPUT}-{n}"
            held[tag] = set()
        held[tag].add(name)
        where[name] = tag
    return where


def publish(held, files):
    """Upload `files`, making releases as needed; {name: its address}."""
    old = set(held)
    where = spread(held, [f.name for f in files])
    base = f"https://github.com/{os.environ['GH_REPO']}/releases/download"
    for tag in dict.fromkeys(where.values()):
        if tag not in old:
            text = f"Continuação de `{OUTPUT}`, que encheu. Gerado automaticamente: não edite."
            gh("release", "create", tag, "--prerelease", "--title", f"Catálogo do jogo: {tag} (automático)", "--notes", text)
        gh("release", "upload", tag, "--clobber", *[str(f) for f in files if where[f.name] == tag])
    return {name: f"{base}/{tag}/{name}" for name, tag in where.items()}


def release_assets(rel):
    repo = os.environ["GH_REPO"]
    r = gh("api", "--paginate", f"repos/{repo}/releases/{rel['id']}/assets?per_page=100", "--jq", ".[]")
    return [
        {"id": a["id"], "name": a["name"], "size": a["size"], "url": a["browser_download_url"], "tag": rel["tag_name"],
         "digest": a.get("digest")}
        for a in map(json.loads, r.stdout.splitlines())
        if a["state"] == "uploaded"
    ]


def source_assets():
    repo = os.environ["GH_REPO"]
    r = gh("api", "--paginate", f"repos/{repo}/releases?per_page=100", "--jq", ".[] | {id, tag_name, draft}")
    out = []
    for rel in map(json.loads, r.stdout.splitlines()):
        if rel["tag_name"].startswith(SOURCE) and not rel["draft"]:
            out += release_assets(rel)
    return out


def published():
    """The catalogue as it is online; an empty one when there is none yet."""
    rel = release(OUTPUT)
    if rel is None or not any(a["name"] == "catalog.json" for a in release_assets(rel)):
        return empty()
    with tempfile.TemporaryDirectory() as d:
        gh("release", "download", OUTPUT, "-p", "catalog.json", "-D", d)
        c = json.loads(pathlib.Path(d, "catalog.json").read_text())
    if c.get("version") != VERSION:
        return empty()
    whole(c)
    if c.get("converter", 1) < CONVERTER:
        forget_failures(c)
        c["converter"] = CONVERTER
    return c


def ensure_releases():
    if release(SOURCE) is None:
        gh("release", "create", SOURCE, "--prerelease", "--title", "Conteúdo do Wugen (envie aqui)", "--notes", NOTES)
    if release(OUTPUT) is None:
        text = "Gerado automaticamente a partir do release `conteudo`. O jogo lê daqui: não edite."
        gh("release", "create", OUTPUT, "--prerelease", "--title", "Catálogo do jogo (automático)", "--notes", text)


def summary(catalog):
    n = {k: sum(i["kind"] == k for i in catalog["items"]) for k in ("char", "stage", "music")}
    lines = [
        "## Catálogo",
        f"{n['char']} personagens, {n['stage']} cenários, {n['music']} músicas.",
    ]
    if catalog["failed"]:
        lines += ["", "### Não entraram", "", "| Arquivo | Motivo |", "|---|---|"]
        lines += [f"| {f['file']} | {f['error'].replace('|', '/')} |" for f in catalog["failed"]]
    if catalog.get("universes"):
        lines += ["", "### Universos", ""]
        lines += [f"- {g['name']}: {len(g['chars'])}" for g in catalog["universes"]]
    if catalog.get("notes"):
        lines += ["", "### Para conferir no universos.txt", ""]
        lines += [f"- {n}" for n in catalog["notes"]]
    text = "\n".join(lines) + "\n"
    print(text)
    if p := os.environ.get("GITHUB_STEP_SUMMARY"):
        pathlib.Path(p).write_text(text)


def sync(a):
    ensure_releases()
    catalog = published()
    if a.retry:
        forget_failures(catalog)
    assets, copies = one_each(source_assets())
    rehome(catalog, assets, copies)
    new, gone = todo(catalog, assets)

    def read(asset):
        with tempfile.TemporaryDirectory() as d:
            gh("release", "download", asset["tag"], "-p", asset["name"], "-D", d)
            return pathlib.Path(d, asset["name"]).read_text(errors="replace")

    texts = [read(a) for a in group_lists(assets)]
    catalog["holds"] = read_holds([read(a) for a in hold_lists(assets)])
    held = outputs()
    start, tmp = time.time(), pathlib.Path(tempfile.mkdtemp())
    stale = drop(catalog, gone)
    while True:
        batch, new = new[:BATCH], new[BATCH:]
        out, art = tmp / "out", tmp / "art"
        for d in (out, art):
            shutil.rmtree(d, ignore_errors=True)
            d.mkdir()
        for k, asset in enumerate(batch):
            if time.time() - start > BUDGET:
                new = batch[k:] + new
                break
            print(f"{asset['name']} ({asset['size'] >> 10} KB)", flush=True)
            src, work = tmp / "src", tmp / "work"
            for d in (src, work):
                shutil.rmtree(d, ignore_errors=True)
            src.mkdir()
            gh("release", "download", asset["tag"], "-p", asset["name"], "-D", str(src))
            items, fails = convert(asset, src / asset["name"], work, a.rugen, a.data)
            before = len(catalog["items"])
            merge(catalog, asset, items, fails)
            for it in catalog["items"][before:]:
                if it["kind"] == "music":
                    continue
                shutil.move(work / it["file"], out / it["file"])
                if it["face"]:
                    shutil.move(work / it["face"]["file"], art / it["face"]["file"])
        art_pack(catalog, [i for i in catalog["items"] if i.get("face")], art, out)
        urls = publish(held, sorted(out.iterdir()))
        for i in catalog["items"] + catalog["packs"]:
            if i["file"] in urls and i.get("kind") != "music":
                i["url"] = urls[i["file"]]
        apply_groups(catalog, texts, list_keys(assets))
        # after its files: it must never name one that is not there yet
        (tmp / "catalog.json").write_text(finish(catalog))
        gh("release", "upload", OUTPUT, "--clobber", str(tmp / "catalog.json"))
        keep = {i["file"] for i in catalog["items"]} | {p["file"] for p in catalog["packs"]}
        for name in set(stale) - keep:
            for tag, there in held.items():
                if name in there:
                    gh("release", "delete-asset", tag, name, "--yes", check=False)
                    there.discard(name)
        stale = []
        if not new or time.time() - start > BUDGET:
            break
    if new:
        print(f"::warning::{len(new)} arquivos ficam para a próxima execução")
    summary(catalog)


def local(a):
    files, out = pathlib.Path(a.files), pathlib.Path(a.out)
    out.mkdir(parents=True, exist_ok=True)
    was = out / "catalog.json"
    catalog = whole(json.loads(was.read_text())) if was.is_file() else empty()
    assets = [
        {"id": p.name, "name": p.name, "size": p.stat().st_size, "url": a.base + p.name}
        for p in sorted(files.iterdir())
        if p.is_file()
    ]
    new, gone = todo(catalog, assets)
    stale = drop(catalog, gone)
    with tempfile.TemporaryDirectory() as t:
        art = pathlib.Path(t, "art")
        art.mkdir()
        for asset in new:
            work = pathlib.Path(t, "work")
            items, fails = convert(asset, files / asset["name"], work, a.rugen, a.data)
            before = len(catalog["items"])
            merge(catalog, asset, items, fails)
            for it in catalog["items"][before:]:
                if it["kind"] == "music":
                    shutil.copy(files / it["file"], out / it["file"])
                    continue
                it["url"] = a.base + it["file"]
                shutil.move(work / it["file"], out / it["file"])
                if it["face"]:
                    shutil.move(work / it["face"]["file"], art / it["face"]["file"])
        art_pack(catalog, [i for i in catalog["items"] if i.get("face")], art, out)
    for p in catalog["packs"]:
        p["url"] = a.base + p["file"]
    keep = {i["file"] for i in catalog["items"]} | {p["file"] for p in catalog["packs"]}
    for name in set(stale) - keep:
        (out / name).unlink(missing_ok=True)
    read = lambda a: (files / a["name"]).read_text(errors="replace")
    catalog["holds"] = read_holds([read(a) for a in hold_lists(assets)])
    apply_groups(catalog, [read(a) for a in group_lists(assets)], list_keys(assets))
    was.write_text(finish(catalog))
    summary(catalog)


def check(_):
    if release(SOURCE) is None or release(OUTPUT) is None:
        return
    catalog = published()
    assets, copies = one_each(source_assets())
    homes = rehome(catalog, assets, copies)
    new, gone = todo(catalog, assets)
    moved = lists_moved(catalog, assets)
    print(f"{len(new)} novos, {len(gone)} removidos, universos {'mudaram' if moved else 'iguais'}")
    if homes:
        print("arquivos mudaram de release")
    moved = name_old(catalog) or moved or homes
    if not new and not gone and not moved:
        sys.exit(3)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("what", choices=["check", "sync", "local"])
    for o in ("--rugen", "--data", "--files", "--out", "--base"):
        ap.add_argument(o)
    ap.add_argument("--retry", action="store_true", help="try the files that failed again")
    a = ap.parse_args()
    {"check": check, "sync": sync, "local": local}[a.what](a)


if __name__ == "__main__":
    main()
