import tempfile
import unittest
from pathlib import Path
from inventory import exe_candidates, steam_games, make_game

class InventoryTests(unittest.TestCase):
    def test_library_discovery(self):
        with tempfile.TemporaryDirectory() as tmp:
            root=Path(tmp)/"Steam"; lib=Path(tmp)/"OtherLibrary"
            (root/"steamapps").mkdir(parents=True)
            folder=lib/"steamapps/common/Multi Turret Academy Demo"
            folder.mkdir(parents=True)
            (folder/"Multi Turret Academy.exe").touch()
            (folder/"UnityCrashHandler64.exe").touch()
            (root/"steamapps/libraryfolders.vdf").write_text('"path" "'+str(lib).replace("\\","\\\\")+'"',encoding="utf-8")
            (lib/"steamapps/appmanifest_123.acf").write_text('"appid" "123"\n"name" "Multi Turret Academy Demo"\n"installdir" "Multi Turret Academy Demo"',encoding="utf-8")
            games=list(steam_games(root))
            self.assertEqual(len(games),1)
            self.assertEqual(games[0].exe,"Multi Turret Academy.exe")
    def test_ambiguous(self):
        with tempfile.TemporaryDirectory() as tmp:
            d=Path(tmp); (d/"First.exe").touch(); (d/"Second.exe").touch()
            exe, candidates=exe_candidates(d,"Unknown")
            self.assertEqual(exe,"")
            self.assertEqual(len(candidates),2)
    def test_epic_launch(self):
        with tempfile.TemporaryDirectory() as tmp:
            d=Path(tmp); (d/"bin").mkdir(); (d/"bin/game.exe").touch()
            self.assertEqual(make_game("Game","Epic",d,"bin/game.exe").exe,"game.exe")
if __name__=="__main__": unittest.main()
