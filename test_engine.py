import unittest
from engine import SubtitleGate, parse_subtitle, pixel_region, is_game_path

class EngineTests(unittest.TestCase):
    def test_stability(self):
        g=SubtitleGate()
        self.assertIsNone(g.feed("Клифф: Привет!",0))
        self.assertEqual(g.feed("Клифф: Привет!",.3),("Клифф","Привет!"))
        self.assertIsNone(g.feed("Клифф: Привет!",.6))
    def test_repeat_after_blank(self):
        g=SubtitleGate()
        g.feed("Привет",0); g.feed("Привет",.3)
        g.feed("",1); g.feed("",4)
        self.assertIsNone(g.feed("Привет",4.1))
        self.assertEqual(g.feed("Привет",4.4),("","Привет"))
    def test_new(self):
        g=SubtitleGate()
        g.feed("Первый текст",0); g.feed("Первый текст",.3)
        self.assertIsNone(g.feed("Второй текст",.5))
        self.assertEqual(g.feed("Второй текст",.8),("","Второй текст"))
    def test_parse(self):
        self.assertEqual(parse_subtitle("Клифф: Первая строка\nВторая строка"),("Клифф","Первая строка Вторая строка"))
        self.assertEqual(parse_subtitle("Неизвестный текст"),("","Неизвестный текст"))
    def test_game_path(self):
        self.assertTrue(is_game_path(r"D:\\SteamLibrary\\steamapps\\common\\Multi Turret Academy Demo\\Multi Turret Academy.exe"))
        self.assertTrue(is_game_path(r"D:\\Other\\Duckov.exe",["Duckov.exe"]))
        self.assertFalse(is_game_path(r"C:\\Program Files\\Browser\\browser.exe"))
        self.assertFalse(is_game_path(r"D:\\SteamLibrary\\steamapps\\common\\Game\\UnityCrashHandler64.exe"))
    def test_region(self):
        self.assertEqual(pixel_region((-1920,0,0,1080),(.1,.5,.8,.5)),(-1728,540,-192,1080))
        with self.assertRaises(ValueError): pixel_region((0,0,100,100),(.9,.9,.4,.4))

if __name__=="__main__": unittest.main()
