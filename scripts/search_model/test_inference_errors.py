"""Pinned native failure categories; no model, network or GPU allocation."""
import io
import json
from pathlib import Path
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch
from test_runtime import load

errors, worker = load('inference_errors'), load('worker')


class NativeFailureProtocol(unittest.TestCase):
    def test_workers_reply_to_invalid_json_and_continue_to_the_next_request(self):
        library = Mock(spec=[
            "clip_search_backend_init", "clip_search_open", "clip_search_embedding_size",
            "clip_search_close", "clip_answer_open", "clip_answer_close", "clip_answer_generate",
        ])
        library.clip_search_embedding_size.return_value = worker.DIMENSION
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            (root / "runtime.json").write_text(json.dumps({
                "model_revision": "fixture", "llama_revision": "fixture", "shim_sha256": "fixture",
            }))
            for role in ("embedding", "answer"):
                with self.subTest(role=role):
                    invalid = b"[broken\nnull\n[]\n"
                    if role == "embedding":
                        invalid += b'{"id":5,"op":"audio","data":"UklGRg=="}\n'
                    request_stream = io.BytesIO(invalid + b'{"id":9,"op":"quit"}\n')
                    args = SimpleNamespace(
                        role=role, runtime=root, models=root, device="cpu", text_only=False,
                        answer_provider="qwen3.5-9b",
                    )
                    replies = []
                    with patch.object(worker.c, "CDLL", return_value=library), \
                         patch.object(worker, "configure"), \
                         patch.object(worker, "selected_device", return_value=("cpu", "cpu")), \
                         patch.object(worker.sys, "stdin", SimpleNamespace(buffer=request_stream)), \
                         patch.object(worker, "emit", side_effect=replies.append):
                        worker.serve(args)
                    self.assertTrue(replies[0]["ready"])
                    self.assertEqual(replies[-1], {"id": 9, "ok": True})
                    expected_ids = [None, None, None, 5] if role == "embedding" else [None, None, None]
                    self.assertEqual([reply["id"] for reply in replies[1:-1]], expected_ids)
                    self.assertTrue(all(reply["kind"] == "request" for reply in replies[1:-1]))

    def test_embedding_native_compute_failures_are_distinct_from_invalid_inputs(self):
        for message, expected in [('llama_process failed (-2)','backend'),
                                  ('llama_process failed (-3)','backend'),
                                  ('the encoder failed on /owned/input.png','backend'),
                                  ('llama_process failed (-1)','request'),
                                  ('text exceeds context (4096 tokens, limit 2048)','request'),
                                  ('out of memory is user text','request')]:
            with self.subTest(message=message):
                with self.assertRaises(ValueError) as failure:
                    errors.embedding_error(message)
                reply = errors.error_reply(17, failure.exception)
                self.assertEqual(reply['id'],17)
                self.assertEqual(reply['kind'],expected)
                self.assertFalse(reply['ok'])

    def test_answer_context_grammar_and_output_statuses_do_not_request_backend_replay(self):
        for status in [0,1,3,4]:
            self.assertEqual(errors.generation_status(status),status)
        with self.assertRaises(ValueError) as failure:
            errors.generation_status(2)
        self.assertEqual(errors.error_reply(1,failure.exception)['kind'],'backend')

    def test_actual_embedding_encoder_routes_native_result_through_protocol_category(self):
        class Library:
            message = b'llama_process failed (-2)'
            def clip_search_token_count(self, model, text): return 8
            def clip_search_embed_texts(self, model, pointers, count, output, error, size):
                error.value = self.message
                return 1
        library = Library()
        for message, expected in [(b'llama_process failed (-2)','backend'),(b'batch full','request')]:
            library.message = message
            with self.assertRaises(ValueError) as failure:
                worker.encode(library,None,{'op':'text','inputs':['owned']})
            self.assertEqual(errors.error_reply(4,failure.exception)['kind'],expected)


if __name__=='__main__':
    unittest.main()
