#!/bin/sh
# SPDX-License-Identifier: MIT
#
# Compiles the AAC library for overseer on Fedora, and puts it in the folder
# above this one, or in the folder that you give. Read README.md first.
set -eu

cd -- "$(dirname -- "$0")"
folder=${1:-..}

case "$(uname -m)" in
    x86_64) name=liboverseer-aac-linux-x64.so ;;
    aarch64) name=liboverseer-aac-linux-arm64.so ;;
    *)
        echo "There is no AAC library for this type of computer: $(uname -m)" >&2
        exit 1
        ;;
esac

if ! command -v cargo >/dev/null; then
    echo "Cargo is not installed. Use: sudo dnf install cargo gcc" >&2
    exit 1
fi

echo "This downloads and compiles the Fraunhofer FDK AAC Codec Library for Android."
echo "Its license is in the file NOTICE. It gives no patent license."

cargo build --release --locked --target-dir target
# A new file, and then a new name: overseer can have the old file open.
cp target/release/liboverseer_aac.so "$folder/$name.new"
mv -f "$folder/$name.new" "$folder/$name"
echo "The library is ready: $(cd "$folder" && pwd)/$name"
