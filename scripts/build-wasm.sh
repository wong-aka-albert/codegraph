#!/usr/bin/env bash
# 构建 wasm 版关系图,并把体积压到最小。
#
# 这条链有三个"踩过一次"的点,改之前先读完:
#
# 1. feature flag 必须显式给。
#    开了 `lto = "fat"` + `opt-level = "z"` 之后,LLVM 会生成 `memory.copy` 和
#    `i32.trunc_sat_*`,两者都需要打开对应 feature。不给 flag 的表现极容易误判:
#    wasm-opt 117 会先报校验错、再连带 abort 在 `Precompute.cpp:838`,看起来像
#    "binaryen 优化器有 bug";换到 134 结果一模一样。
#    真正的报错要加到 `--verbose` 或者去掉 2>/dev/null 才看得见。
#
# 2. 不要用 `--all-features`。
#    它能多压 3 MB(18 → 15),但会打开 `compact-imports`,浏览器直接
#    `CompileError: Invalid import kind 126`。只开下面这一组,市面浏览器都支持。
#
# 3. `png` 和 `bevy_ui_render` 不能从 bevy 特性里砍。
#    砍了之后编译照样通过:前者让 `viz --snapshot` 运行时报
#    "The image format Png is not supported",后者让所有文字**静默消失**
#    (不报错、不 panic)。只能靠截图发现。
set -euo pipefail

ROOT=$(cd "$(dirname "$0")/.." && pwd)
CRATE="$ROOT/crates/codegraph-viz-web"
PROFILE=wasm-release          # 见根 Cargo.toml:lto=fat / opt-level=z / panic=abort
OUT="${1:-$CRATE/dist}"

command -v wasm-pack >/dev/null || { echo "缺少 wasm-pack" >&2; exit 1; }
rustup target list --installed | grep -q wasm32-unknown-unknown \
  || { echo "缺少 target:rustup target add wasm32-unknown-unknown" >&2; exit 1; }

# wasm-pack 自带的 wasm-opt 可能是几年前的老版本;有 WASM_OPT 就用指定的。
# 注意别用 `find ... | head -1`:head 提前退出会让 find 收到 SIGPIPE,
# 在 `set -o pipefail` 下整条命令变失败、脚本无声退出。
pick_wasm_opt() {
  local c
  for c in \
    "${WASM_OPT:-}" \
    "$(command -v wasm-opt 2>/dev/null || true)" \
    "$(ls "${LOCALAPPDATA:-/nonexistent}/.wasm-pack"/*/bin/wasm-opt.exe 2>/dev/null | head -1 || true)" \
    "$(ls "${HOME:-/nonexistent}/.wasm-pack"/*/bin/wasm-opt.exe 2>/dev/null | head -1 || true)"; do
    [ -n "$c" ] && [ -x "$c" ] && { printf '%s\n' "$c"; return 0; }
  done
  return 1
}
WASM_OPT=$(pick_wasm_opt || true)
[ -n "$WASM_OPT" ] || { echo "找不到 wasm-opt(可设 WASM_OPT=/path/to/wasm-opt)" >&2; exit 1; }
echo "wasm-opt: $("$WASM_OPT" --version)"

# --no-opt:先让 wasm-pack 跳过它自己那趟(flags 不全),下面自己跑一次。
wasm-pack build "$CRATE" --target web --out-dir pkg-raw --profile "$PROFILE" --no-opt

RAW="$CRATE/pkg-raw/codegraph_viz_web_bg.wasm"
rm -rf "$CRATE/pkg"; mkdir -p "$CRATE/pkg"
cp "$CRATE"/pkg-raw/*.js "$CRATE"/pkg-raw/*.d.ts "$CRATE"/pkg-raw/package.json "$CRATE/pkg/" 2>/dev/null || true

"$WASM_OPT" "$RAW" -o "$CRATE/pkg/codegraph_viz_web_bg.wasm" -Oz \
  --enable-bulk-memory --enable-bulk-memory-opt \
  --enable-nontrapping-float-to-int --enable-sign-ext \
  --enable-mutable-globals --enable-reference-types --enable-multivalue

mkdir -p "$OUT"
cp "$CRATE/web/index.html" "$OUT/"
cp -r "$CRATE/pkg" "$OUT/pkg"

raw=$(stat -c%s "$RAW" 2>/dev/null || stat -f%z "$RAW")
out=$(stat -c%s "$OUT/pkg/codegraph_viz_web_bg.wasm" 2>/dev/null || stat -f%z "$OUT/pkg/codegraph_viz_web_bg.wasm")
gz=$(gzip -c "$OUT/pkg/codegraph_viz_web_bg.wasm" | wc -c)
printf 'wasm  %d MB -> %d MB  (gzip %.1f MB)\n' $((raw/1048576)) $((out/1048576)) \
  "$(echo "$gz" | awk '{print $1/1048576}')"
echo "产物:$OUT  (把 graph.json 放进去即可用任意静态服务器打开)"