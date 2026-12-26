import unittest
from unittest.mock import patch
from neural_tts import VOICES, DEFAULT_VOICE, make_tts, VoiceboxTTS
from cuda_tts import CudaTTS
from gpu_worker import complete_audio, token_budget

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

class CompleteSpeechTests(unittest.TestCase):
    def test_budget_has_headroom(self):
        self.assertGreaterEqual(token_budget("а" * 100), 396)
        self.assertLessEqual(token_budget("а" * 600), 2048)

    def test_capped_clip_retried_and_not_returned(self):
        from unittest.mock import Mock
        model = Mock()
        model.model.speech_tokenizer.get_decode_upsample_rate.return_value = 10
        text = "Последнее слово не должно теряться."
        budget = token_budget(text)
        model.generate_custom_voice.side_effect = [([bytes(budget * 10)], 24000),
                                                   ([bytes(50)], 24000)]
        audio, sr = complete_audio(model,text,"Serena",lambda:None)
        self.assertEqual(len(audio),50)
        self.assertEqual(sr,24000)
        self.assertEqual(model.generate_custom_voice.call_count,2)
        self.assertGreater(model.generate_custom_voice.call_args.kwargs["max_new_tokens"],budget)

    def test_twice_capped_clip_fails(self):
        from unittest.mock import Mock
        model = Mock()
        model.model.speech_tokenizer.get_decode_upsample_rate.return_value = 10
        model.generate_custom_voice.side_effect = lambda **kw: ([bytes(kw["max_new_tokens"]*10)],24000)
        with self.assertRaisesRegex(RuntimeError,"incomplete clip discarded"):
            complete_audio(model,"Привет","Serena",lambda:None)
        self.assertEqual(model.generate_custom_voice.call_count,2)

if __name__=="__main__": unittest.main()
