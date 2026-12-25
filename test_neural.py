import unittest
from unittest.mock import patch
from neural_tts import VOICES, DEFAULT_VOICE, make_tts, VoiceboxTTS
from cuda_tts import CudaTTS

class NeuralRoutingTests(unittest.TestCase):
    def test_preferred_voices(self):
        self.assertEqual(list(VOICES.values())[:4],["Serena","Vivian","Ono_Anna","Sohee"])
        self.assertEqual(VOICES[DEFAULT_VOICE],"Serena")
    def test_cuda_selected(self):
        with patch("neural_tts.cuda_configuration",return_value={"python":"fixture","torch_site":"fixture"}):
            self.assertIsInstance(make_tts(),CudaTTS)
    def test_voicebox_fallback(self):
        with patch("neural_tts.cuda_configuration",return_value=None):
            self.assertIsInstance(make_tts(),VoiceboxTTS)
    def test_cuda_stop_without_worker(self):
        engine=CudaTTS()
        engine.close()
        self.assertTrue(engine.closed.is_set())
        self.assertIsNone(engine.proc)

if __name__=="__main__": unittest.main()
