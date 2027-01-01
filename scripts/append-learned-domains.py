#!/usr/bin/env python3
"""将 ws2tcp-local 学习到的域名追加为 GFWList 规则。"""
import argparse
import fcntl
import os
from pathlib import Path
import re
import subprocess
import sys

DEFAULT_TARGET = Path("/data/repos/gfwlist/custom-domains.txt")
LABEL = re.compile(r"[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?")


def candidates(text):
    names = set()
    for number, line in enumerate(text.splitlines(), 1):
        name = line.strip().lower().removesuffix(".")
        if not line.strip() or line.lstrip().startswith(("#", "!")):
            continue
        labels = name.split(".")
        if (len(name) > 253 or len(labels) < 2 or labels[-1].isdigit()
                or not all(LABEL.fullmatch(label) for label in labels)):
            raise ValueError(f"第 {number} 行不是纯域名，已停止写入：{line!r}")
        names.add(name)
    return sorted(names, key=lambda name: (name.count("."), name))


def new_rules(existing, names):
    # 只把无附加条件的域名规则视为覆盖整个子树。
    covered = set(re.findall(
        r"(?m)^[ \t]*\|\|([a-z0-9.-]+)\^?[ \t]*\r?$", existing.lower()
    ))
    covered = {host.rstrip(".") for host in covered}
    rules = []
    for name in names:
        parts = name.split(".")
        if any(".".join(parts[i:]) in covered for i in range(len(parts))):
            continue
        covered.add(name)
        rules.append("||" + name)
    return rules


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    source = parser.add_mutually_exclusive_group()
    source.add_argument("--control", help="运行中代理的 Unix 控制套接字")
    source.add_argument("--input", help="读取 learn export 导出的纯域名文件，- 表示标准输入")
    parser.add_argument("--target", type=Path, default=DEFAULT_TARGET,
                        help="目标文件，默认 %(default)s")
    parser.add_argument("--dry-run", action="store_true", help="仅预览待追加规则")
    args = parser.parse_args()
    if args.input:
        text = sys.stdin.read() if args.input == "-" else Path(args.input).read_text(encoding="utf-8")
    else:
        command = [os.getenv("WS2TCP_LOCAL_BIN", "ws2tcp-local"), "learn", "export"]
        if args.control:
            command.extend(["--control", args.control])
        text = subprocess.check_output(command, encoding="utf-8", timeout=30)
    names = candidates(text)
    with args.target.open("rb" if args.dry_run else "r+b") as file:
        fcntl.flock(file, fcntl.LOCK_SH if args.dry_run else fcntl.LOCK_EX)
        original = file.read()
        rules = new_rules(original.decode("utf-8"), names)
        if rules and not args.dry_run:
            newline = b"\r\n" if b"\r\n" in original else b"\n"
            prefix = newline if original and not original.endswith(b"\n") else b""
            file.seek(0, os.SEEK_END)
            file.write(prefix + newline.join(rule.encode("ascii") for rule in rules) + newline)
            file.flush()
            os.fsync(file.fileno())
    for rule in rules:
        print(rule)
    print(f"{'待追加' if args.dry_run else '已追加'} {len(rules)} 条规则，目标文件 {args.target}", file=sys.stderr)


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError, subprocess.SubprocessError) as error:
        sys.exit(f"操作失败：{error}")
