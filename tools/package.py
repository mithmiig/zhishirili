#!/usr/bin/env python3
"""凡日历发布打包脚本：构建 → 暂存 → zip → Inno Setup → 校验清单。
（基于知时日历 Mad-hu/zhishi-calendar 改造，MIT 协议）

用法（仓库根目录或任意目录）：
    python tools/package.py                 # 完整打包
    python tools/package.py --skip-build    # 复用现有 release 产物
    python tools/package.py --no-installer  # 只出便携 zip（CI 无 Inno Setup 时）

产物（dist/）：
    ZhishiCalendar-<ver>-windows-x64.zip
    ZhishiCalendar-<ver>-Setup-x64.exe
    SHA256SUMS.txt
    update.json          # 应用内自动更新读取的版本清单
"""

from __future__ import annotations

import argparse
import datetime as dt
import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent

# CI（Windows 英语环境）下控制台默认 cp1252，统一改用 UTF-8 输出中文
for _s in (sys.stdout, sys.stderr):
    if hasattr(_s, "reconfigure"):
        _s.reconfigure(encoding="utf-8", errors="replace")
DIST = ROOT / "dist"
STAGE_ROOT = DIST / "stage"
STAGE = STAGE_ROOT / "ZhishiCalendar"
REPO_URL = "https://github.com/mithmiig/zhishirili"


def run(cmd: list[str], cwd: Path | None = None) -> None:
    print("+", " ".join(str(c) for c in cmd), flush=True)
    env = os.environ.copy()
    cargo_bin = Path.home() / ".cargo" / "bin"
    if cargo_bin.is_dir():
        env["PATH"] = str(cargo_bin) + os.pathsep + env.get("PATH", "")
    r = subprocess.run(cmd, cwd=str(cwd) if cwd else None, env=env)
    if r.returncode != 0:
        sys.exit(f"命令失败（exit={r.returncode}）: {' '.join(str(c) for c in cmd)}")


def cargo_version() -> str:
    txt = (ROOT / "zhishi-calendar" / "Cargo.toml").read_text(encoding="utf-8")
    m = re.search(r'(?m)^version\s*=\s*"([^"]+)"', txt)
    if not m:
        sys.exit("无法从 zhishi-calendar/Cargo.toml 读取版本号")
    return m.group(1)


def sha256(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def find_iscc(explicit: str | None) -> str | None:
    candidates: list[Path] = []
    if explicit:
        candidates.append(Path(explicit))
    env_home = os.environ.get("INNO_SETUP_HOME")
    if env_home:
        candidates.append(Path(env_home) / "ISCC.exe")
    # 优先标准安装目录（新版在前）；PATH 里可能残留旧版 Inno Setup 5，不能直接用
    for base in (os.environ.get("ProgramFiles", r"C:\Program Files"),
                 os.environ.get("ProgramFiles(x86)", r"C:\Program Files (x86)")):
        for ver in ("Inno Setup 7", "Inno Setup 6"):
            candidates.append(Path(base) / ver / "ISCC.exe")
    found = shutil.which("ISCC") or shutil.which("iscc")
    if found:
        candidates.append(Path(found))
    for c in candidates:
        if c.is_file():
            return str(c)
    return None


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--version", default=None)
    ap.add_argument("--skip-build", action="store_true")
    ap.add_argument("--no-installer", action="store_true")
    ap.add_argument("--iscc", default=None)
    args = ap.parse_args()

    version = args.version or cargo_version()
    print(f"== 凡日历 {version} 打包 ==")

    if not args.skip_build:
        run(["cargo", "build", "--release", "--locked"], ROOT / "zhishi-clock")
        run(["cargo", "build", "--release", "--locked"], ROOT / "zhishi-calendar")

    exe = ROOT / "zhishi-calendar" / "target" / "release" / "zhishi-calendar.exe"
    dll = ROOT / "zhishi-clock" / "target" / "release" / "zhishi_clock.dll"
    for p in (exe, dll):
        if not p.is_file():
            sys.exit(f"缺少构建产物: {p}")

    # 1) 暂存
    if STAGE_ROOT.exists():
        shutil.rmtree(STAGE_ROOT)
    STAGE.mkdir(parents=True)
    shutil.copy2(exe, STAGE / "zhishi-calendar.exe")
    shutil.copy2(dll, STAGE / "zhishi_clock.dll")
    shutil.copy2(ROOT / "installer" / "使用说明.txt", STAGE / "使用说明.txt")
    for name in ("LICENSE", "THIRD-PARTY-NOTICES.md"):
        src = ROOT / name
        if src.is_file():
            shutil.copy2(src, STAGE / name)

    # 2) 便携 zip（顶层目录 ZhishiCalendar/）
    DIST.mkdir(exist_ok=True)
    zip_name = f"ZhishiCalendar-{version}-windows-x64.zip"
    zip_path = DIST / zip_name
    if zip_path.exists():
        zip_path.unlink()
    with zipfile.ZipFile(zip_path, "w", zipfile.ZIP_DEFLATED, compresslevel=9) as z:
        z.writestr("ZhishiCalendar/", b"")
        for f in sorted(STAGE.iterdir()):
            z.write(f, f"ZhishiCalendar/{f.name}")
    print(f"便携包: {zip_path.name}  {zip_path.stat().st_size} 字节")

    # 3) Inno Setup 安装包
    setup_path: Path | None = None
    if not args.no_installer:
        iscc = find_iscc(args.iscc)
        if not iscc:
            sys.exit("未找到 ISCC.exe：请安装 Inno Setup 6.5+ / 7，或用 --iscc 指定路径")
        setup_name = f"ZhishiCalendar-{version}-Setup-x64.exe"
        setup_path = DIST / setup_name
        run([iscc,
             f"/DAppVersion={version}",
             f"/DStageDir={STAGE}",
             f"/DOutDir={DIST}",
             str(ROOT / "installer" / "zhishi-calendar.iss")])
        if not setup_path.is_file():
            sys.exit(f"安装包未生成: {setup_path}")
        print(f"安装包: {setup_path.name}  {setup_path.stat().st_size} 字节")
    else:
        print("跳过安装包（--no-installer）")

    # 4) 校验清单 + update.json
    assets: dict[str, dict[str, object]] = {
        "zip": {"name": zip_name, "size": zip_path.stat().st_size, "sha256": sha256(zip_path)},
    }
    sum_lines = [f"{assets['zip']['sha256']} *{zip_name}"]
    if setup_path is not None:
        assets["setup"] = {
            "name": setup_path.name,
            "size": setup_path.stat().st_size,
            "sha256": sha256(setup_path),
        }
        sum_lines.append(f"{assets['setup']['sha256']} *{setup_path.name}")
    (DIST / "SHA256SUMS.txt").write_text("\n".join(sum_lines) + "\n", encoding="utf-8")

    now = dt.datetime.now(dt.timezone.utc).replace(microsecond=0).isoformat().replace("+00:00", "Z")
    manifest = {
        "version": version,
        "tag": f"v{version}",
        "published_at": now,
        "notes_url": f"{REPO_URL}/releases/tag/v{version}",
        "assets": assets,
    }
    (DIST / "update.json").write_text(json.dumps(manifest, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    print("\n== 完成 ==")
    for line in sum_lines:
        print(" ", line)
    print("  update.json:", json.dumps(manifest["assets"], ensure_ascii=False))


if __name__ == "__main__":
    main()
