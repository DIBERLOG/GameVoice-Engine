"""Read-only local game catalogue. No launcher login, downloads or broad disk search."""
from __future__ import annotations

from dataclasses import dataclass
import ctypes
import json
import os
from pathlib import Path
import re
import winreg

@dataclass(frozen=True)
class Game:
    name: str
    source: str
    directory: Path
    exe: str = ""
    candidates: tuple[str, ...] = ()


def key(text):
    return re.sub(r"[^a-z0-9а-яё]", "", text.casefold())


def vdf_fields(text):
    return dict(re.findall(r'"([^"\r\n]+)"\s+"([^"\r\n]+)"',text))


def steam_libraries(root):
    root=Path(root)
    result={root}
    file=root/"steamapps"/"libraryfolders.vdf"
    try:
        for path in re.findall(r'"path"\s+"([^"\r\n]+)"',file.read_text(encoding="utf-8-sig",errors="replace")):
            result.add(Path(path.replace("\\\\","\\")))
    except OSError: pass
    return result


def excluded_exe(name):
    name=name.casefold()
    return any(s in name for s in ("crashhandler","crashreport","unins","launcher","setup","redistributable","redist","easyanticheat","battleye","vc_redist","unitycrash","cleanup","updater","benchmark","server","toolkit"))


def exe_candidates(directory, title):
    """Bounded traversal of game executable folders, never asset trees."""
    directory=Path(directory)
    pending=[(directory,0)]
    visited=0
    names=set()
    wanted={"bin","bin64","binaries","win64","win32","x64","x86","content","game","windows","shipping","retail"}
    title_key=key(title)
    folder_key=key(directory.name)
    while pending and visited<70:
        path,depth=pending.pop(0)
        visited+=1
        try:
            for entry in path.iterdir():
                if entry.is_symlink() or getattr(entry,"is_junction",lambda:False)(): continue
                if entry.is_file() and entry.suffix.casefold()==".exe" and not excluded_exe(entry.name):
                    names.add(entry.name)
                elif depth<3 and entry.is_dir() and (entry.name.casefold() in wanted or key(entry.name) in (title_key,folder_key) or (depth==0 and len(pending)<20 and (entry/"Binaries").is_dir())):
                    pending.append((entry,depth+1))
        except OSError: continue
    ordered=tuple(sorted(names,key=str.casefold))
    exact=[n for n in ordered if key(Path(n).stem) in (title_key,folder_key,title_key.removesuffix("demo"),folder_key.removesuffix("demo"),title_key.removesuffix("enhanced"),folder_key.removesuffix("enhanced"))]
    if len(exact)==1: return exact[0],ordered
    if len(ordered)==1: return ordered[0],ordered
    shipping=[n for n in ordered if "shipping" in n.casefold()]
    if len(shipping)==1: return shipping[0],ordered
    return "",ordered


def make_game(name,source,dir,launch=""):
    directory=Path(dir)
    if not directory.is_dir(): return None
    if launch:
        path=directory/launch.replace("/",os.sep)
        try:
            if path.resolve().is_relative_to(directory.resolve()) and path.is_file() and path.suffix.casefold()==".exe":
                return Game(name,source,directory,path.name,(path.name,))
        except OSError: pass
    exe,candidates=exe_candidates(directory,name)
    return Game(name,source,directory,exe,candidates)


def steam_games(root):
    for library in steam_libraries(root):
        try: manifests=list((library/"steamapps").glob("appmanifest_*.acf"))
        except OSError: continue
        for manifest in manifests:
            try: fields=vdf_fields(manifest.read_text(encoding="utf-8-sig",errors="replace"))
            except OSError: continue
            if not fields.get("name") or not fields.get("installdir"): continue
            # Steamworks redistributables are not games.
            if fields.get("appid")=="228980" or "redistributables" in fields["name"].casefold(): continue
            if Path(fields["installdir"]).name!=fields["installdir"]: continue
            game=make_game(fields["name"],"Steam",library/"steamapps"/"common"/fields["installdir"])
            if game: yield game


def registry_values(hive,path,view=0):
    try:
        with winreg.OpenKey(hive,path,0,winreg.KEY_READ|view) as k:
            result={}
            for i in range(winreg.QueryInfoKey(k)[1]):
                name,value,_=winreg.EnumValue(k,i)
                result[name.casefold()]=value
            return result
    except OSError: return {}


def gog_games():
    for view in (winreg.KEY_WOW64_32KEY,winreg.KEY_WOW64_64KEY):
        parent="SOFTWARE\\GOG.com\\Games"
        try:
            with winreg.OpenKey(winreg.HKEY_LOCAL_MACHINE,parent,0,winreg.KEY_READ|view) as k:
                ids=[winreg.EnumKey(k,i) for i in range(winreg.QueryInfoKey(k)[0])]
        except OSError: continue
        for ident in ids:
            fields=registry_values(winreg.HKEY_LOCAL_MACHINE,parent+"\\"+ident,view)
            if fields.get("gamename") and fields.get("path"):
                game=make_game(fields["gamename"],"GOG",fields["path"],fields.get("exe",""))
                if game: yield game


def epic_games():
    directory=Path(os.environ.get("ProgramData",r"C:\ProgramData"))/"Epic/EpicGamesLauncher/Data/Manifests"
    try: manifests=list(directory.glob("*.item"))
    except OSError: return
    for manifest in manifests:
        try:
            d=json.loads(manifest.read_text(encoding="utf-8-sig"))
            if d.get("bIsIncompleteInstall") or not d.get("InstallLocation") or not d.get("DisplayName"): continue
            game=make_game(d["DisplayName"],"Epic",d["InstallLocation"],d.get("LaunchExecutable",""))
            if game: yield game
        except (OSError,ValueError,TypeError): continue


def local_game_roots():
    mask=ctypes.windll.kernel32.GetLogicalDrives()
    for i in range(26):
        if not mask & (1<<i): continue
        root=Path(chr(65+i)+":/")
        # Only fixed or removable local disks, not network shares.
        if ctypes.windll.kernel32.GetDriveTypeW(str(root)) not in (2,3): continue
        for name,source in (("Games","Папка Games"),("Game","Папка Game"),("XboxGames","Xbox"),("GOG Games","GOG"),("Epic Games","Epic"),("SteamLibrary/steamapps/common","Steam"),("Steam/steamapps/common","Steam"),("Program Files/Epic Games","Epic"),("Program Files (x86)/Steam/steamapps/common","Steam"),("Program Files/Steam/steamapps/common","Steam")):
            yield root/name,source
    yield Path.home()/"Games","Папка Games"
    yield Path.home()/"Documents/Games","Папка Games"


def installed_games():
    games={}
    def add(game):
        try: ident=str(game.directory.resolve()).casefold()
        except OSError: ident=str(game.directory).casefold()
        if ident not in games: games[ident]=game
    steam_roots={Path(os.environ.get("ProgramFiles(x86)",r"C:\Program Files (x86)"))/"Steam"}
    for hive,path,view in ((winreg.HKEY_CURRENT_USER,"Software\\Valve\\Steam",0),(winreg.HKEY_LOCAL_MACHINE,"SOFTWARE\\Valve\\Steam",winreg.KEY_WOW64_32KEY)):
        v=registry_values(hive,path,view)
        for k in ("steampath","installpath"):
            if v.get(k): steam_roots.add(Path(v[k]))
    for root in steam_roots:
        for game in steam_games(root): add(game)
    for game in epic_games(): add(game)
    for game in gog_games(): add(game)
    for root,source in local_game_roots():
        try:
            if not root.is_dir(): continue
            for directory in root.iterdir():
                if not directory.is_dir() or directory.is_symlink() or getattr(directory,"is_junction",lambda:False)(): continue
                if directory.name.casefold() in ("steamworks shared","gamesave","minecraft launcher","redistributables"): continue
                if str(directory.resolve()).casefold() in games: continue
                game=make_game(directory.name,source,directory)
                # Raw folders without an identifiable executable aren't labelled installed.
                if game and game.candidates: add(game)
        except OSError: continue
    return sorted(games.values(),key=lambda g:(g.name.casefold(),g.source))
