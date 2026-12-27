#!/bin/sh
# Builds the small tmux that the Mac app brings along, for computers that have
# neither Rex, tmux nor herdr. It needs only what macOS itself has: all else is
# inside. Run it once before packaging the Mac app; without it the app is built
# all the same, and brings none.
set -eu
here=$(cd "$(dirname "$0")" && pwd)
work=${TMPDIR:-/tmp}/comet-tmux-$$
mkdir -p "$work"
trap 'rm -rf "$work"' EXIT

fetch() { # <name> <address> <sha256>
  curl -fsSL "$2" -o "$work/$1.tar"
  echo "$3  $work/$1.tar" | shasum -a 256 -c - > /dev/null || { echo "$1 is not what it should be" >&2; exit 1; }
  mkdir "$work/$1"
  tar -xf "$work/$1.tar" -C "$work/$1" --strip-components 1
}
fetch tmux https://github.com/tmux/tmux/releases/download/3.8a/tmux-3.8a.tar.gz \
  fabf29af2d69e2760f3d07aed912f281907290a25ec4459e31e4b8cff154d0c9
fetch libevent https://github.com/libevent/libevent/releases/download/release-2.1.13-stable/libevent-2.1.13-stable.tar.gz \
  f7e9383b8c0baa81b687e5b5eecc01beefaf1b19b64151d95ed61647fe7a315c
fetch utf8proc https://github.com/JuliaStrings/utf8proc/archive/refs/tags/v2.12.0.tar.gz \
  f564011d38b2888d583d510b08e69ffa15aa117155db1b9b49ef1dfe1fa25111
# The makers of tmux do not trust the calloc of macOS.
fetch jemalloc https://github.com/jemalloc/jemalloc/releases/download/5.4.0/jemalloc-5.4.0.tar.bz2 \
  200776fac271093e7c2f21edd6d62657ecd2be578d9328633f2a86bfa6ef4f1d

export MACOSX_DEPLOYMENT_TARGET=14.0
export CFLAGS="-Os -arch arm64" LDFLAGS="-arch arm64 -Wl,-dead_strip"
# What Homebrew or others have must not get in.
export PATH=/usr/bin:/bin:/usr/sbin:/sbin PKG_CONFIG=/usr/bin/false
lib=$work/lib
mkdir -p "$lib/lib" "$lib/include"
made() { # <name>, with how to make it on standard input
  (cd "$work/$1" && sh -eu) > "$work/$1.log" 2>&1 || { tail -20 "$work/$1.log" | cut -c1-200 >&2; return 1; }
}
export lib
made libevent << 'HOW' &
./configure --host=aarch64-apple-darwin --disable-shared --disable-openssl --disable-samples \
  --disable-libevent-regress --disable-debug-mode --prefix="$lib"
make -j4
make install
HOW
one=$!
made jemalloc << 'HOW' &
./configure --host=aarch64-apple-darwin --disable-shared --disable-cxx --disable-stats --disable-doc --with-lg-page=14 --prefix="$lib"
make -j4 build_lib_static
make install_include install_lib_static
HOW
two=$!
made utf8proc << 'HOW'
cc $CFLAGS -DUTF8PROC_STATIC -c utf8proc.c -o utf8proc.o
ar rcs "$lib/lib/libutf8proc.a" utf8proc.o
cp utf8proc.h "$lib/include/"
HOW
wait $one
wait $two
# Nothing calls jemalloc by its name: it takes over by itself, once it is in.
made tmux << 'HOW'
./configure --host=aarch64-apple-darwin --enable-utf8proc --enable-jemalloc --with-TERM=tmux-256color --sysconfdir=/etc \
  CPPFLAGS="-DUTF8PROC_STATIC" LIBEVENT_CORE_CFLAGS="-I$lib/include" LIBEVENT_CORE_LIBS="$lib/lib/libevent_core.a" \
  LIBUTF8PROC_CFLAGS="-I$lib/include" LIBUTF8PROC_LIBS="$lib/lib/libutf8proc.a" \
  JEMALLOC_CFLAGS="-I$lib/include" JEMALLOC_LIBS="-Wl,-force_load,$lib/lib/libjemalloc.a" \
  LIBNCURSES_CFLAGS=" " LIBNCURSES_LIBS="-lncurses"
make -j4
HOW

if otool -L "$work/tmux/tmux" | tail -n +2 | grep -v '^[[:space:]]*/usr/lib/'; then
  echo "it needs a library that not every Mac has" >&2
  exit 1
fi
strip "$work/tmux/tmux"
codesign --force --sign - --identifier tmux "$work/tmux/tmux" 2> /dev/null
{
  for what in "tmux:COPYING" "libevent:LICENSE" "utf8proc:LICENSE.md" "jemalloc:COPYING"; do
    printf '=== %s ===\n\n' "${what%%:*}"
    cat "$work/${what%%:*}/${what#*:}"
    printf '\n'
  done
} > "$here/LICENSES"
mv "$work/tmux/tmux" "$here/tmux"
"$here/tmux" -V
