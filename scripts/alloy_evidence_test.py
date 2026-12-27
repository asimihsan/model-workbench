import unittest

from forgejo.alloy_evidence import AlloyReceipt, verify_alloy_run


class AlloyEvidenceTests(unittest.TestCase):
    def setUp(self) -> None:
        self.expected = {"Legal": True, "Claim": False}
        self.legal_solutions: list[object] = [{}]
        self.receipt: AlloyReceipt = {
            "solver": "sat4j",
            "repeat": 1,
            "commands": {
                "Legal": {"name": "Legal", "type": "run", "solution": self.legal_solutions},
                "Claim": {"name": "Claim", "type": "check"},
            },
        }
        self.progress = "00. run Legal     0" + "\b" * 5 + "    1/1     SAT\n"

    def test_accepts_completed_commands(self) -> None:
        verify_alloy_run(self.receipt, self.progress + "01. check Claim 0 UNSAT\n", self.expected)

    def test_empty_receipt_is_not_a_negative_verdict(self) -> None:
        for result in ("", "01. check Claim !failed to solve\n", "01. check Claim !not UNSAT\n"):
            with (
                self.subTest(result=result),
                self.assertRaisesRegex(ValueError, "Alloy terminal results"),
            ):
                verify_alloy_run(self.receipt, self.progress + result, self.expected)

    def test_rejects_receipt_with_an_extra_solution(self) -> None:
        self.legal_solutions.append({})
        with self.assertRaisesRegex(ValueError, "structural control Legal"):
            verify_alloy_run(
                self.receipt, self.progress + "01. check Claim 0 UNSAT\n", self.expected
            )
