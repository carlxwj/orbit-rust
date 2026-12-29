"""Écrit THIRD-PARTY-NOTICES.txt : chaque bibliothèque liée dans orbit.exe, sa licence et le texte de celle-ci.
Usage : python tools/notices.py"""
import collections, json, pathlib, subprocess

root = pathlib.Path(__file__).resolve().parent.parent
meta = json.loads(subprocess.run(
    ["cargo", "metadata", "--format-version", "1", "--locked", "--filter-platform", "x86_64-pc-windows-msvc"],
    cwd=root, capture_output=True, check=True, encoding="utf-8").stdout)
# Seulement ce qui finit dans l'exe : ni les outils de build, ni les tests.
nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
seen, todo = set(), [meta["resolve"]["root"]]
while todo:
    i = todo.pop()
    if i not in seen:
        seen.add(i)
        todo += [d["pkg"] for d in nodes[i]["deps"] if any(k["kind"] is None for k in d["dep_kinds"])]
packages = sorted((p for p in meta["packages"] if p["id"] in seen and p["name"] != "orbit"), key=lambda p: p["name"])
texts = collections.defaultdict(list)
out = ["Bibliothèques utilisées par Orbit", "=" * 33, ""]
for p in packages:
    name = f"{p['name']} {p['version']}"
    out.append(f"{name} : {p['license'] or 'voir le texte'} : {p['repository'] or ''}")
    for f in sorted(pathlib.Path(p["manifest_path"]).parent.iterdir()):
        if f.is_file() and f.name.upper().startswith(("LICENSE", "LICENCE", "COPYING", "NOTICE", "UNLICENSE")):
            texts[f.read_text("utf-8", "replace").strip()].append(name)
for file, what in [
    ("winutil", "Catalogue d'applis, réglages et réparations de Windows, tirés de WinUtil (christitustech/winutil)"),
    ("crapfixer", "Réglages de Windows, tirés de CrapFixer (builtbybel/CrapFixer)"),
    ("win-tweak", "Réglages de Windows, tirés de Win-Tweak (minosh-aluthge/win-Tweak)"),
]:
    texts[(root / f"assets/{file}-LICENSE.txt").read_text("utf-8").strip()].append(what)
for text, names in texts.items():
    out += ["", "-" * 80, ", ".join(dict.fromkeys(names)), "-" * 80, text]
(root / "THIRD-PARTY-NOTICES.txt").write_text("\n".join(out) + "\n", "utf-8", newline="\n")
without = [p["name"] for p in packages if not any(f"{p['name']} {p['version']}" in n for n in texts.values())]
print(len(packages), "bibliothèques,", len(texts), "textes ; sans texte fourni :", ", ".join(without) or "aucune")
