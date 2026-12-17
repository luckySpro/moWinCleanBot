#!/usr/bin/env bash
# 用法：scripts/checkpoint.sh "<阶段>" "<完成了什么>" "<下一步>"
# 追加进度 → 提交 → 推送（重试 3 次）→ 核对远端。拒绝在 main/master 上运行。
set -euo pipefail
[ $# -eq 3 ] || { echo "用法: $0 <阶段> <完成了什么> <下一步>" >&2; exit 2; }
cd "$(git rev-parse --show-toplevel)"
branch=$(git rev-parse --abbrev-ref HEAD)
case "$branch" in main|master) echo "拒绝在 $branch 上 checkpoint" >&2; exit 1;; esac
printf '| %s | %s | %s | %s |\n' "$(date -u '+%Y-%m-%d %H:%M')" "$1" "$2" "$3" >> docs/v1/PROGRESS.md
git add -A
git commit -q -m "checkpoint($1): $2" -m "下一步：$3" \
  -m "Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>"
for i in 1 2 3; do
  if git push -q -u origin "$branch"; then break; fi
  [ "$i" -eq 3 ] && { echo "推送失败：只保存在本地" >&2; exit 1; }
  sleep $((i * 4))
done
local_sha=$(git rev-parse HEAD)
remote_sha=$(git ls-remote origin "refs/heads/$branch" | cut -f1)
[ "$local_sha" = "$remote_sha" ] || { echo "远端 $remote_sha 与本地 $local_sha 不一致" >&2; exit 1; }
echo "已存档 $branch @ ${local_sha:0:7}"
