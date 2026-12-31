#!/bin/sh
# Kalino on this Linux desktop (or Mac) in one line, its compiled programs:
#     curl -LsSf <this file's raw address> | sh
# It finds this system's newest package in the release's SHA256SUMS, downloads it, checks it against its SHA-256,
# unpacks it into the versions folder, ~/.kalino/versions/<version>/ by default, and points ~/.local/bin/kalino at it.
# When ~/.local/bin is not on PATH (a Mac's own PATH lacks it), a line in the shell's profile puts it there. No root;
# run it again to update, or to mend an install that lost a file (the link moves to the new version in one step). Once
# the new version is in place, the versions an installer put there before go, each the files its record lists: those
# in the versions folder, those an earlier installer put beside Kalino's files (~/.kalino/<version>/) and in
# ~/.local/share/kalino/; one still running stays, and goes as the new one starts (kalino asks so: KALINO_TIDY).
# kalino moves what else an earlier version kept into its own folder as it starts. Kalino's settings, keys and records
# are kalino's to keep, in its own folder: nothing here writes or moves them.
# To remove Kalino: delete ~/.local/bin/kalino, Kalino's folder ~/.kalino (its settings, keys and records, and the
# versions) and the folder the versions are in where it is another, and that line; on Linux,
# ~/.local/share/applications/kalino.desktop; on a Mac, Kalino.app (in /Applications or ~/Applications).
#   KALINO_INSTALL_DIR  the folder the versions go into, each in versions/<version>/ there (kalino update names the one
#                 its version is kept in). Without it nor KALINO_HOME, the one an earlier install put Kalino in (the
#                 kalino link leads there), else Kalino's folder. For a folder of one's own:
#                 curl -LsSf <this file's raw address> | KALINO_INSTALL_DIR=/path/to/folder sh
#   KALINO_HOME   Kalino's folder, its settings, keys and records in it (~/.kalino by default); the versions go there
#                 too unless KALINO_INSTALL_DIR names another
#   KALINO_FROM   where the release is: a URL or a folder with SHA256SUMS and the packages (GitHub's latest release
#                 by default)
#   KALINO_PACKAGE  a package already unpacked, its files in this folder (the disk image's Kalino.app hands over its
#                 own): installed as a downloaded one is once unpacked, its version the one its kalino says. With it,
#                 KALINO_FROM is refused.
#   KALINO_BIN    where the kalino link goes (~/.local/bin by default)
#   KALINO_NO_MODIFY_PATH   set: no profile is changed
#   KALINO_NEWEST set: the newest version for this system is said, and nothing is installed (kalino update asks so)
#   KALINO_ENTRY  a folder with kalino-agent (an install uv or pipx made): on Linux, Kalino put among the desktop's
#                 applications with it where it is not yet (or its entry's program is gone) and the desktop can show its
#                 window, saying so; nothing else is done, nor said (kalino asks so as it starts)
#   KALINO_TIDY   the folder of an install an installer made, with KALINO_INSTALL_DIR the folder it is kept in (kalino
#                 names both as it starts): where the kalino link leads to it, moved into the versions folder there
#                 where an earlier installer put it beside Kalino's files (the link, and on Linux the entry among the
#                 applications, led there), then the versions before it gone as an install has them go. Its new folder
#                 said where it was moved, nothing else said; nothing is downloaded.
set -eu

FROM=${KALINO_FROM:-https://github.com/anycua/kalino/releases/latest/download}
INSTALL=${KALINO_INSTALL_DIR:-${KALINO_HOME:-$HOME/.kalino}}    # the folder the versions go into
VERSIONS=versions               # there, the versions folder: each version in it, <version>/ (crates/wire/src/folder.rs)
SHARE=${XDG_DATA_HOME:-$HOME/.local/share}      # the user's own data, as the desktop has it
EARLIER=$SHARE/kalino                           # where an installer put the versions before Kalino had its folder
BIN=${KALINO_BIN:-$HOME/.local/bin}
RECORD=installed.txt            # in an install's folder: its package's SHA-256, then the files it put there

say() { printf '%s\n' "$*"; }
fail() { say "$*" >&2; exit 1; }

# Whether $1 names a version, as a version's folder is named: digits and dots
is_version() {
    case $1 in ''|*[!0-9.]*) return 1 ;; esac
}

# The folder $1 as the system has it, each link on the way followed; nothing, and false, where there is none. Only in a
# command substitution: it changes the folder it runs in.
real() {
    CDPATH='' cd -P -- "$1" 2> /dev/null && pwd -P
}

# a file of the release, to stdout
get() {
    case $FROM in
        http://*|https://*)
            if command -v curl > /dev/null 2>&1; then curl -fsSL "$FROM/$1"
            elif command -v wget > /dev/null 2>&1; then wget -qO- "$FROM/$1"
            else fail "Kalino's installer needs curl or wget."
            fi ;;
        *) cat "$FROM/$1" ;;
    esac
}

sha256() {
    if command -v sha256sum > /dev/null 2>&1; then sha256sum "$1" | cut -d' ' -f1
    else shasum -a 256 "$1" | cut -d' ' -f1
    fi
}

# Whether the folder $1 holds all that the package with the SHA-256 $2 put there: what it wrote down, every file of it.
whole() {
    [ -f "$1/$RECORD" ] || return 1
    first=1
    while IFS= read -r file; do
        if [ "$first" = 1 ]; then
            [ "$file" = "$2" ] || return 1
            first=0
        else
            [ -f "$1/$file" ] || return 1
        fi
    done < "$1/$RECORD"
    [ "$first" = 0 ]
}

# Puts $BIN on the PATH of every terminal opened from now on, by a line in the file this user's shell reads as it starts
# (not a second time where the line is), and says how to go on.
on_path() {
    dir=$BIN
    case $BIN in "$HOME"/*) dir="\$HOME${BIN#"$HOME"}" ;; esac
    line="export PATH=\"$dir:\$PATH\""
    case ${SHELL:-} in
        */zsh) file=${ZDOTDIR:-$HOME}/.zshrc ;;
        */bash)
            file=$HOME/.bashrc
            if [ "$(uname -s)" = Darwin ]; then     # a Mac's terminal opens a login shell, which reads the first of these
                file=$HOME/.bash_profile
                for f in .bash_profile .bash_login .profile; do
                    if [ -e "$HOME/$f" ]; then file=$HOME/$f; break; fi
                done
            fi ;;
        */fish)
            file=${XDG_CONFIG_HOME:-$HOME/.config}/fish/conf.d/kalino.fish
            line="set -gx PATH \"$dir\" \$PATH" ;;
        *) file=$HOME/.profile ;;
    esac
    if [ -z "${KALINO_NO_MODIFY_PATH:-}" ]; then
        if grep -qsxF -- "$line" "$file" || {
            mkdir -p "${file%/*}" && {
                [ ! -s "$file" ] || say ""           # after a last line with no end, too
                say "# where the kalino command is"
                say "$line"
            } >> "$file"
        } 2> /dev/null; then
            say "A line in $file puts $BIN on your PATH."
            say "Open a new terminal window and run: kalino"
            say "Or start it in this one: $BIN/kalino"
            return
        fi
    fi
    say "$BIN is not on your PATH: add it (for example: $line in your shell's profile), then run: kalino"
}

# Whether this Linux has WebKitGTK 4.1, which Kalino's window needs, as the system's loader lists its libraries
has_webkitgtk() {
    { ldconfig -p 2> /dev/null || /sbin/ldconfig -p 2> /dev/null; } | grep -q 'libwebkit2gtk-4\.1\.so\.0'
}

# Where Kalino's entry among the desktop's applications is
ENTRIES=$SHARE/applications

# Kalino among the desktop's applications (its menu, its grid of apps): an entry that opens the version in $1 as the
# app, which shows its window and runs the core, on a desktop with WebKitGTK 4.1. Without it, the line that gets it
# (none for KALINO_ENTRY); nothing is installed here.
app_entry() {
    if ! has_webkitgtk; then
        [ -n "${KALINO_ENTRY:-}" ] || say "Kalino's window needs WebKitGTK 4.1, which this system lacks. To have it: sudo apt install libwebkit2gtk-4.1-0 (Fedora: sudo dnf install webkit2gtk4.1), then run this installer again. Until then, run kalino in a terminal."
        return 0
    fi
    mkdir -p "$ENTRIES"
    icon=$1/kalino-mark.png                     # an older package has its SVG alone
    [ -f "$icon" ] || icon=$1/kalino-mark.svg
    {
        say "[Desktop Entry]"
        say "Type=Application"
        say "Name=Kalino"
        say "Exec=\"$1/kalino-agent\" --app"
        say "Icon=$icon"
        say "Terminal=false"
        say "Categories=Utility;"
    } > "$ENTRIES/kalino.desktop.new" && mv -f "$ENTRIES/kalino.desktop.new" "$ENTRIES/kalino.desktop"
    say "Kalino is among your applications: open it there."
}

# Kalino's entry among the applications for the install in KALINO_ENTRY, where there is none whose program is there
entry_only() {
    [ "$(uname -s)" = Linux ] || return 0
    [ -x "$KALINO_ENTRY/kalino-agent" ] || return 0
    named=$(sed -n 's/^Exec="\([^"]*\)".*/\1/p' "$ENTRIES/kalino.desktop" 2> /dev/null || true)
    [ -n "$named" ] && [ -x "$named" ] && return 0
    app_entry "$KALINO_ENTRY"
}

# The files the record at $1 lists, one a line: those in its folder alone (none with .. in its path).
listed() {
    sed 1d "$1" | while IFS= read -r file || [ -n "$file" ]; do
        case /$file/ in //|*/../*) ;; *) say "$file" ;; esac
    done
}

# The record of the files in the folder $1, written there: the package's SHA-256 $2, then each file, in order.
recorded() {
    { say "$2"; (cd "$1" && find . -type f ! -name "$RECORD" | sed 's|^\./||' | sort); } > "$1/$RECORD"
}

# Whether a program of the install in the folder $1 (as real names it) runs: on Linux, one the system says it was
# started from there (/proc, the user's own processes); on a Mac, one that has a program of it open (lsof, asked once
# for all the programs its record lists). Elsewhere none is known to.
running() {
    if [ -d /proc/self ]; then
        [ -n "$(find /proc/[0-9]*/exe -maxdepth 0 -lname "$1/*" 2> /dev/null)" ]
        return
    fi
    command -v lsof > /dev/null 2>&1 || return 1
    at=$1
    set --
    while IFS= read -r file; do
        [ -z "$file" ] || [ ! -x "$at/$file" ] || set -- "$@" "$at/$file"
    done <<LISTED
$(listed "$at/$RECORD")
LISTED
    [ $# -gt 0 ] && [ -n "$(lsof -t -- "$@" 2> /dev/null)" ]
}

# The install in the folder $1 gone, as its record has it: the files it lists, then the record, once none of them is
# left; then each folder they were in that is empty now, and the install's folder (rmdir removes no other). What the
# record does not list stays, and the folder it is in. A case in a command substitution has each pattern in both
# parentheses: bash 3.2, a Mac's sh, ends it at the first one left open.
gone() {
    folders=$(listed "$1/$RECORD" | while IFS= read -r file; do
                  rm -f "$1/$file" 2> /dev/null || :
                  while case $file in (*/*) ;; (*) false ;; esac; do
                      file=${file%/*}
                      say "$file"
                  done
              done | LC_ALL=C sort -ru)               # a folder after those in it
    if listed "$1/$RECORD" | while IFS= read -r file; do
           if [ -e "$1/$file" ] || [ -L "$1/$file" ]; then exit 1; fi
       done; then
        rm -f "$1/$RECORD" 2> /dev/null || :
    fi
    printf '%s\n' "$folders" | while IFS= read -r within; do
        [ -z "$within" ] || rmdir "$1/$within" 2> /dev/null || :
    done
    rmdir "$1" 2> /dev/null || :
}

# Whether the folder $1 is an install an installer made: named as a version is, with a record whose first line is a
# SHA-256
installed() {
    is_version "${1##*/}" && [ -f "$1/$RECORD" ] || return 1
    sha=$(sed -n 1p "$1/$RECORD")
    [ ${#sha} -eq 64 ] && case $sha in *[!0-9a-f]*) false ;; esac
}

# The versions an installer put in place before the one in the folder $1, gone now that the kalino link leads to it:
# each install (installed) in the versions folder, beside Kalino's files (where an installer before put them) and in
# $EARLIER (before Kalino had its folder). One a program of which runs stays, to go at a later start of this one
# (KALINO_TIDY). $EARLIER goes once empty; kalino moves the rest of it (the records of runs, spend) into its folder as
# it starts.
others_gone() {
    keep=$(real "$1")
    for record in "$INSTALL/$VERSIONS"/*/"$RECORD" "$INSTALL"/*/"$RECORD" "$EARLIER"/*/"$RECORD"; do
        [ -f "$record" ] || continue
        dir=$(real "${record%/*}") || continue
        if [ "$dir" != "$keep" ] && installed "$dir" && ! running "$dir"; then
            gone "$dir"
        fi
    done
    rmdir "$EARLIER" 2> /dev/null || :
}

# The version made in the folder $1 put in place, $folder, by a rename: an install there before (one that lost a file)
# moved aside first, and back where the rename fails; gone at the end (leave).
put_in_place() {
    if [ -e "$folder" ]; then
        aside=$(mktemp -d "$INSTALL/$VERSIONS/.replaced-XXXXXX")
        mv "$folder" "$aside/"
    fi
    if ! mv "$1" "$folder"; then
        [ -z "${aside:-}" ] || mv "$aside/$version" "$folder"       # as it was
        fail "Kalino could not be put in $folder."
    fi
}

# The kalino link led to the version in $folder, in one step
linked() {
    ln -sf "$folder/kalino" "$BIN/kalino.new"
    mv -f "$BIN/kalino.new" "$BIN/kalino"
}

# What this run made goes however it ends: the download and the folder it unpacked into, and an install it put aside
# (as its record has it). dash runs an EXIT trap on exit alone, so a signal exits first.
leave() {
    rm -rf ${work:+"$work"} ${stage:+"$stage"}
    if [ -n "${aside:-}" ]; then
        [ ! -f "$aside/$version/$RECORD" ] || gone "$aside/$version"
        rmdir "$aside" 2> /dev/null || :
    fi
}

# The install in KALINO_TIDY, where the kalino link leads to it: where an earlier installer put it, copied into the
# versions folder of KALINO_INSTALL_DIR's (each file its record lists, as it is: a link to the same file would have
# lsof take the one for the other), put in place as an install is, the link and the entry among the applications led
# there; then the versions before it gone. Nothing where it lost a file (the installer run again mends it), nor where a
# folder of its version there is not Kalino's.
tidy() {
    from=$(real "$KALINO_TIDY") || return 0
    version=${from##*/}
    installed "$from" || return 0
    folder=$INSTALL/$VERSIONS/$version
    led=$(readlink "$BIN/kalino" 2> /dev/null) || return 0
    led=$(real "${led%/*}") || return 0
    [ "$led" = "$from" ] || [ "$led" = "$(real "$folder")" ] || return 0
    if [ "$from" != "$(real "$folder")" ]; then
        want=$(sed -n 1p "$from/$RECORD")
        whole "$from" "$want" || return 0
        if ! whole "$folder" "$want"; then
            if { [ -e "$folder" ] || [ -L "$folder" ]; } && [ ! -f "$folder/$RECORD" ]; then return 0; fi
            trap leave EXIT
            trap 'exit 130' INT
            trap 'exit 143' TERM
            [ -d "$INSTALL/$VERSIONS" ] || (umask 077 && mkdir -p "$INSTALL/$VERSIONS")
            stage=$(mktemp -d "$INSTALL/$VERSIONS/.unpacking-XXXXXX")
            mkdir "$stage/$version"
            listed "$from/$RECORD" | while IFS= read -r file; do
                case $file in (*/*) mkdir -p "$stage/$version/${file%/*}" ;; esac
                cp -p "$from/$file" "$stage/$version/$file"
            done
            recorded "$stage/$version" "$want"
            put_in_place "$stage/$version"
            moved=$folder
        fi
        [ "$led" != "$from" ] || linked
        named=$(sed -n 's/^Exec="\([^"]*\)".*/\1/p' "$ENTRIES/kalino.desktop" 2> /dev/null || true)
        if [ -n "$named" ] && [ "$(real "${named%/*}" || :)" = "$from" ]; then
            app_entry "$folder" > /dev/null
        fi
    fi
    others_gone "$folder"
    [ -z "${moved:-}" ] || say "$moved"
}

# All of it in one function, called on the last line: a download cut short runs nothing.
main() {
    if [ -n "${KALINO_ENTRY:-}" ]; then
        entry_only
        return
    fi
    if [ -n "${KALINO_TIDY:-}" ]; then
        tidy
        return
    fi
    machine=$(uname -m)
    if [ "$(uname -s)" = Darwin ]; then
        version=$(sw_vers -productVersion 2> /dev/null || true)
        major=${version%%.*}
        case $major in ''|*[!0-9]*) major=0 ;; esac     # a version that cannot be read counts as too old
        [ "$major" -ge 15 ] || fail "Kalino needs macOS 15 or later; this Mac has ${version:-an unknown version}."
        # a shell under Rosetta 2 says x86_64 on Apple silicon, where the Mac's own programs run as they are
        if [ "$machine" = x86_64 ] && [ "$(sysctl -n hw.optional.arm64 2> /dev/null || true)" = 1 ]; then
            machine=arm64
        fi
    fi
    case "$(uname -s)-$machine" in
        Linux-x86_64|Linux-amd64) platform=linux-x86_64 ;;
        Linux-aarch64|Linux-arm64) platform=linux-aarch64 ;;
        Darwin-arm64) platform=macos-arm64 ;;
        Darwin-x86_64) platform=macos-x86_64 ;;
        Darwin-*) fail "Kalino's Mac programs are built for Apple silicon and Intel; this Mac is $machine." ;;
        *) fail "Kalino runs on Linux (x86_64 or aarch64) and Macs (Apple silicon or Intel); this is $(uname -s) $machine." ;;
    esac
    if [ "${platform%%-*}" = linux ]; then           # the programs are built against glibc 2.28
        glibc=$(getconf GNU_LIBC_VERSION 2> /dev/null | cut -d' ' -f2)
        major=${glibc%%.*} minor=${glibc#*.}
        minor=${minor%%.*}
        case "$major$minor" in ''|*[!0-9]*) fail "Kalino needs glibc 2.28 or later; this system has none that says so." ;; esac
        if [ "$major" -lt 2 ] || { [ "$major" -eq 2 ] && [ "$minor" -lt 28 ]; }; then
            fail "Kalino needs glibc 2.28 or later; this system has $glibc."
        fi
    fi
    work=$(mktemp -d)
    trap leave EXIT
    trap 'exit 130' INT
    trap 'exit 143' TERM
    if [ -n "${KALINO_PACKAGE:-}" ]; then
        [ -z "${KALINO_FROM:-}" ] || fail "Set one of KALINO_PACKAGE and KALINO_FROM."
        [ -x "$KALINO_PACKAGE/kalino" ] || fail "$KALINO_PACKAGE holds no Kalino package (no kalino in it)."
        version=$("$KALINO_PACKAGE/kalino" --version 2> /dev/null | awk '{ print $NF }')
        is_version "$version" || fail "The kalino in $KALINO_PACKAGE says no version."
        want=$(sha256 "$KALINO_PACKAGE/kalino")       # what tells this install apart from another of its version
    else
        get SHA256SUMS > "$work/SHA256SUMS" || fail "No release at $FROM (its SHA256SUMS could not be read)."
        # the newest version: SHA256SUMS goes by name, where 0.10.0 comes before 0.9.0. A version is numbers parted
        # by dots (crates/kalino/src/update.rs, numbers): a package named otherwise is none of this system's. Each
        # line is sorted by its version alone, every part of it written as twenty digits and the parts it lacks zeros,
        # so 1.2 < 1.2.1, 1.9.9 < 1.10 and 1.2 = 1.2.0
        line=$(grep -E "  kalino-[0-9]+(\.[0-9]+)*-$platform\.tar\.xz\$" "$work/SHA256SUMS" \
               | awk '{ v = $2; sub(/^kalino-/, "", v); sub(/-.*$/, "", v); n = split(v, part, ".")
                        key = ""; for (i = 1; i <= 8; i++) { p = i <= n ? part[i] : "0"
                                                             while (length(p) < 20) p = "0" p; key = key p }
                        print key " " $0 }' \
               | LC_ALL=C sort | tail -1 | cut -d' ' -f2-)
        [ -n "$line" ] || fail "The release at $FROM has no package for $platform."
        want=${line%%  *}
        package=${line#*  }
        version=${package#kalino-}
        version=${version%-"$platform".tar.xz}
        is_version "$version" || fail "The release at $FROM names its package oddly: $package"
    fi
    if [ -n "${KALINO_NEWEST:-}" ]; then
        say "$version"
        return
    fi
    # The folder the versions go into: with none named, the one the kalino link leads into, where an installer put
    # Kalino outside the earlier layout (in a folder KALINO_INSTALL_DIR or KALINO_HOME named before), above its
    # versions folder or, as an installer before had it, above the version's own; a relative one from here
    if [ -z "${KALINO_INSTALL_DIR:-}" ] && [ -z "${KALINO_HOME:-}" ]; then
        was=$(readlink "$BIN/kalino" 2> /dev/null || true)
        up=${was%/*/*}
        case $was in
            /*/*/*) if [ -f "${was%/*}/$RECORD" ] && [ "$up" != "$EARLIER" ]; then
                        INSTALL=$up
                        if [ "${up##*/}" = "$VERSIONS" ] && [ -n "${up%/*}" ]; then INSTALL=${up%/*}; fi
                    fi ;;
        esac
    fi
    case $INSTALL in /*) ;; *) INSTALL=$(pwd)/$INSTALL ;; esac
    folder=$INSTALL/$VERSIONS/$version
    # a folder of the version's name with no record in it is not Kalino's (the folder named may be one of the user's)
    if { [ -e "$folder" ] || [ -L "$folder" ]; } && [ ! -f "$folder/$RECORD" ]; then
        fail "$folder is not Kalino's (it has no $RECORD): move it, or set KALINO_INSTALL_DIR to another folder."
    fi
    # made readable by the user alone where made here, as kalino makes its own folder: by default the versions go there
    [ -d "$INSTALL/$VERSIONS" ] || (umask 077 && mkdir -p "$INSTALL/$VERSIONS")
    mkdir -p "$BIN"
    if whole "$folder" "$want"; then
        say "Kalino $version is already here."
    else
        # unpacked (or copied) beside where it goes, on the same disk, then put in place by a rename: a run cut short
        # leaves no folder half made, as a move from the system's temporary folder (another disk, often) would
        stage=$(mktemp -d "$INSTALL/$VERSIONS/.unpacking-XXXXXX")
        unpacked="$stage/kalino-$version-$platform"
        if [ -n "${KALINO_PACKAGE:-}" ]; then
            say "Installing Kalino $version for $platform from $KALINO_PACKAGE..."
            mkdir "$unpacked"
            # links followed: the disk image's app hands over itself by a link, gone once the image is ejected
            cp -RL "$KALINO_PACKAGE"/. "$unpacked"/ || fail "Kalino could not be copied from $KALINO_PACKAGE."
        else
            case $FROM in
                http://*|https://*) say "Downloading Kalino $version for $platform..." ;;
                *) say "Installing Kalino $version for $platform from $FROM..." ;;
            esac
            get "$package" > "$work/$package" || fail "$package could not be downloaded from $FROM."
            [ "$(sha256 "$work/$package")" = "$want" ] || fail "$package did not come as the release has it (its SHA-256 differs)."
            tar -xJf "$work/$package" -C "$stage" || fail "$package could not be unpacked (tar with xz is needed)."
        fi
        recorded "$unpacked" "$want"
        put_in_place "$unpacked"                        # Kalino's there before, one that lost a file: gone at the end
    fi
    if [ -e "$BIN/kalino" ] || [ -L "$BIN/kalino" ]; then
        case $(readlink "$BIN/kalino" 2> /dev/null || true) in
            "$INSTALL"/*|"$EARLIER"/*) ;;       # an earlier version of this install
            *) say "$BIN/kalino was another kalino (installed some other way): it now runs this one." ;;
        esac
    fi
    linked
    say "Kalino $version is in $folder, and $BIN/kalino runs it."
    if [ "${platform%%-*}" = macos ]; then
        # Kalino.app where it lives (or in ~/Applications), put there by the version's own agent, the program of the
        # app the package carries: the one thing that does it, which the agent does as kalino starts too (an older
        # installer's update leaves it to that)
        "$folder/Kalino.app/Contents/MacOS/kalino-agent" --place-app --core "$folder/kalino" \
            || say "Kalino.app is put in place as kalino starts."
    else
        app_entry "$folder"
    fi
    others_gone "$folder"
    case ":$PATH:" in
        *":$BIN:"*) say "Run: kalino" ;;
        *) on_path ;;
    esac
}

main "$@"
