#!/bin/bash
# Links the Windows program with LLVM's linker. ~/.cache/medea-mingw/root holds two unpacked Debian packages
# (deb.debian.org): mingw-w64-x86-64-dev 12.0.0-5 and gcc-mingw-w64-x86-64-posix-runtime 14.2.0-19+27+b1.
# ~/.cache/medea-mingw/lib/libgcc_eh.a (= libgcc.a) lets programs use the second one's libgcc_s_seh-1.dll:
#   llvm-dlltool -m i386:x86-64 -d gcc_s.def -l libgcc_eh.a     (gcc_s.def lists what the .dll offers)
C="$HOME/.cache/medea-mingw"; L="$C/root/usr/x86_64-w64-mingw32/lib"
exec ld.lld -m i386pep "$L/crt2.o" -L"$C/lib" -L"$L" "$@"
