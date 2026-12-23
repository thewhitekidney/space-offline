"""Tests for tools/status-page.py, on invented rows.

The last class checks the real table, so the gate fails when
`docs/status/progress.tsv` and the page beside it drift. `tools/gate.sh` runs
every `tools/test_*.py`, which is all the wiring `--check` needs.

Run::

    python3 -I tools/test_status_page.py
"""

from __future__ import annotations

import importlib.util
import os
import re
import subprocess
import tempfile
import unittest
import xml.dom.minidom

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(HERE)

_spec = importlib.util.spec_from_file_location("status_page", os.path.join(HERE, "status-page.py"))
sp = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(sp)

THEMES = {"3.1": "Prove things", "3.2": "Build things"}
KNOWN = {"fci_alpha", "fci_beta", "fci_gamma", "smoke_row"}


def row(feature="A thing", state="client-proved", evidence="fci_alpha W2", system="Space", issue="", theme="", note=""):
    return {
        "system": system, "feature": feature, "state": state, "evidence": evidence,
        "issue": issue, "theme": theme, "note": note, "line": 1,
    }


def sample():
    return [
        row("One", "client-proved"),
        row("Two", "done", "tools/thing.sh", system="Tools"),
        row("Three", "built-unproved", "fci_beta red in W2", theme="3.1"),
        row("Four", "partial", "half of it", theme="3.2", system="Tools"),
        row("Five", "stubbed", "an empty answer", theme="3.2"),
        row("Six", "missing", "nothing", theme="3.2"),
        row("Seven", "unknown", "no record", theme="3.1"),
        row("Eight", "parked", "owner", issue="#7", system="Tools", theme="3.2"),
    ]


WAVES = [
    {"wave": "1", "date": "2000-01-01", "sha": "abc1234", "rows": "10", "green": "4", "red": "1",
     "no_verdict": "5", "scope": "partial", "note": "Stopped early"},
    {"wave": "2", "date": "2000-01-02", "sha": "", "rows": "12", "green": "11", "red": "1",
     "no_verdict": "0", "scope": "full", "note": ""},
]


class TestProofs(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = tmp.name
        os.makedirs(os.path.join(self.root, sp.STATUS_DIR))

    def run_of(self, name, *verdicts, day=1):
        d = os.path.join(self.root, name)
        os.makedirs(d)
        path = os.path.join(d, "regress.tsv")
        with open(path, "w", encoding="utf-8") as f:
            f.write("".join(f"{n}\t{code}\n" for n, code in verdicts))
        os.utime(path, (day * 86400 + 43200,) * 2)
        return d

    def test_only_passes_are_recorded_and_the_newest_build_wins(self):
        sp.record_proofs(self.root, self.run_of("a", ("fci_alpha", 0), ("fci_beta", 1), ("fci_gamma", 0), day=9), "1000001")
        sp.record_proofs(self.root, self.run_of("b", ("fci_alpha", 0), ("fci_gamma", 1), day=5), "1000002")
        sp.record_proofs(self.root, self.run_of("c", ("fci_alpha", 0), day=20), "1000001")
        self.assertEqual(sp.read_proofs(self.root),
                         {"fci_alpha": ("1000002", "1970-01-06"), "fci_gamma": ("1000001", "1970-01-10")})

    def test_a_row_shows_the_oldest_of_its_scenarios(self):
        proofs = {"fci_alpha": ("1000002", "2000-02-01"), "fci_beta": ("1000001", "2000-01-01")}
        both = row(evidence="fci_alpha W2, fci_beta W1")
        self.assertIn("*client-proved* (build 1000001, 2000-01-01), fci_alpha", sp.row_line(both, proofs))
        self.assertIn("*client-proved*, fci_gamma", sp.row_line(row(evidence="fci_gamma W2"), proofs))
        open_row = row(state="built-unproved", evidence="fci_alpha red", theme="3.1")
        self.assertNotIn("(build", sp.row_line(open_row, proofs))

    def test_the_headline_counts_rows_proved_on_the_newest_build(self):
        proofs = {"fci_alpha": ("1000002", "2000-02-01"), "fci_beta": ("1000001", "2000-01-01")}
        rows = [row("One"), row("Two", evidence="fci_beta"), row("Three", evidence="fci_gamma")]
        self.assertIn("**1 of 3** client-proved features have passed on client build 1000002", sp.proofs_line(rows, proofs))
        self.assertEqual(sp.proofs_line(rows, {}), "")

    def test_a_scenario_without_a_record_is_named_and_not_counted(self):
        proofs = {"fci_alpha": ("1000002", "2000-02-01")}
        half = row(evidence="fci_alpha W2, fci_delta W2")
        self.assertIn("(build 1000002, 2000-02-01; 1 scenario(s) without a recorded pass)", sp.row_line(half, proofs))
        self.assertIn("**0 of 1**", sp.proofs_line([half], proofs))

    def test_a_malformed_build_is_refused(self):
        run = self.run_of("a", ("fci_alpha", 0))
        with self.assertRaises(sp.Bad):
            sp.record_proofs(self.root, run, "latest")
        with open(os.path.join(self.root, sp.PROOFS), "w", encoding="utf-8") as f:
            f.write("scenario\tbuild\tdate\nfci_alpha\tnew\t2000-01-01\n")
        with self.assertRaises(sp.Bad):
            sp.read_proofs(self.root)


class Counting(unittest.TestCase):
    def test_parked_rows_stay_out_of_the_percentages(self):
        h = sp.headline(sample())
        self.assertEqual(h["counted"], 7)
        self.assertEqual(h["parked"], 1)
        self.assertEqual((h["proved"], h["built"]), (2, 3))
        self.assertEqual((h["proved_pct"], h["built_pct"]), (29, 43))

    def test_every_state_but_parked_has_a_group(self):
        self.assertEqual(set(sp.GROUP_OF) | {"parked"}, set(sp.STATES))

    def test_an_empty_table_is_zero_not_a_crash(self):
        self.assertEqual(sp.headline([])["proved_pct"], 0)


class Validation(unittest.TestCase):
    def check(self, *rows):
        return sp.validate(list(rows), KNOWN, THEMES)

    def test_sound_rows_pass(self):
        self.assertEqual(sp.validate(sample(), KNOWN, THEMES), [])

    def test_a_bad_state_fails(self):
        self.assertTrue(self.check(row(state="nearly")))

    def test_client_proved_needs_a_scenario(self):
        self.assertTrue(self.check(row(evidence="I saw it work")))

    def test_a_census_counts_as_client_evidence(self):
        self.assertEqual(self.check(row(evidence="a census of the build")), [])

    def test_an_unknown_scenario_fails(self):
        self.assertTrue(self.check(row(evidence="fci_nowhere W2")))

    def test_a_scenario_label_is_allowed(self):
        self.assertEqual(self.check(row(evidence="fci_alpha@on W2")), [])

    def test_a_theme_must_be_in_the_plan(self):
        self.assertTrue(self.check(row(state="missing", evidence="x", theme="9.9")))

    def test_a_finished_row_has_no_theme(self):
        self.assertTrue(self.check(row(theme="3.1")))

    def test_the_same_feature_twice_fails(self):
        self.assertTrue(self.check(row(), row()))

    def test_an_issue_reads_hash_n(self):
        self.assertTrue(self.check(row(issue="12")))

    def test_a_client_id_is_refused(self):
        self.assertTrue(self.check(row(note="type 123456789")))


class Audit(unittest.TestCase):
    def run_audit(self, rows, latest, listed=()):
        return sp.audit(rows, KNOWN, latest, list(listed))

    def test_proved_with_a_newer_red_is_flagged(self):
        self.assertTrue(self.run_audit([row()], {"fci_alpha": ("3", False)}))

    def test_unproved_with_a_green_is_flagged(self):
        r = row(state="built-unproved", evidence="fci_beta red in W2", theme="3.1")
        self.assertTrue(self.run_audit([r], {"fci_beta": ("3", True)}))

    def test_an_older_green_wave_in_the_evidence_is_not_a_finding(self):
        self.assertEqual(self.run_audit([row()], {"fci_alpha": ("w14", True)}), [])

    def test_proved_with_no_verdict_is_flagged(self):
        self.assertTrue(self.run_audit([row()], {}))

    def test_a_stub_with_a_green_is_silent(self):
        r = row(state="stubbed", evidence="fci_beta proves the empty answer", theme="3.1")
        self.assertEqual(self.run_audit([r], {"fci_beta": ("3", True)}), [])

    def test_regress_dirs_sort_by_mtime_and_take_every_run(self):
        with tempfile.TemporaryDirectory() as d:
            for name, when, code in (("w14", 2000, "0"), ("wave11", 1000, "1"), ("owed1103a", 3000, "245")):
                os.makedirs(os.path.join(d, f"regress-{name}"))
                path = os.path.join(d, f"regress-{name}/regress.tsv")
                with open(path, "w", encoding="utf-8") as f:
                    f.write(f"fci_alpha\t{code}\n")
                os.utime(path, (when, when))
            runs = sp.regress_dirs(d)
            self.assertEqual([n for n, _ in runs], ["wave11", "w14", "owed1103a"])
            self.assertEqual(sp.newest_verdicts(runs), {"fci_alpha": ("w14", True)})

    def test_agreement_is_silent(self):
        self.assertEqual(self.run_audit([row()], {"fci_alpha": ("2", True)}), [])

    def test_a_row_no_feature_cites_is_flagged(self):
        self.assertTrue(self.run_audit([row()], {"fci_alpha": ("2", True)}, ["fci_gamma"]))

    def test_a_scenario_with_a_verdict_and_no_row_is_flagged(self):
        found = self.run_audit([row()], {"fci_alpha": ("2", True), "fci_gamma": ("2", True)})
        self.assertEqual(len(found), 1)
        self.assertIn("fci_gamma", found[0])

    def test_a_verdict_for_a_non_feature_is_silent(self):
        name = sorted(sp.NOT_FEATURES)[0]
        self.assertEqual(self.run_audit([row()], {"fci_alpha": ("2", True), name: ("2", True)}), [])

    def test_no_verdict_does_not_replace_a_verdict(self):
        with tempfile.TemporaryDirectory() as d:
            paths = []
            for wave, code in (("1", "0"), ("2", "245")):
                path = os.path.join(d, wave)
                with open(path, "w", encoding="utf-8") as f:
                    f.write(f"fci_alpha\t{code}\n")
                paths.append((wave, path))
            self.assertEqual(sp.newest_verdicts(paths), {"fci_alpha": ("1", True)})


class Output(unittest.TestCase):
    def test_every_svg_parses_and_carries_both_themes(self):
        for image in (
            sp.overall_svg(sample()), sp.systems_svg(sample()),
            sp.left_svg(sample(), THEMES), sp.regress_svg(WAVES),
        ):
            xml.dom.minidom.parseString(image)
            self.assertIn("prefers-color-scheme:dark", image)
            self.assertIn('class="bg"', image)

    def all_svgs(self):
        return (
            sp.overall_svg(sample()), sp.systems_svg(sample()),
            sp.left_svg(sample(), THEMES), sp.regress_svg(WAVES),
        )

    def test_an_svg_stays_inside_its_width(self):
        for image in self.all_svgs():
            marks = re.findall(r'<rect x="([\d.]+)" y="(-?[\d.]+)" width="([\d.]+)"', image)
            self.assertTrue(marks)  # a regex that matches nothing would pass vacuously
            for x, y, w in marks:
                self.assertGreaterEqual(float(y), 0)
                self.assertLessEqual(float(x) + float(w), sp.WIDTH - sp.PAD + 1)

    def stress_svgs(self):
        big = [row(f"F{i}", "client-proved" if i % 3 else "missing", "fci_alpha W2" if i % 3 else "x",
                   system="Big", theme="" if i % 3 else "3.1") for i in range(70)]
        longest = max(THEMES.values(), key=len)
        themes = dict(THEMES, **{"3.1": "T" * 40})
        waves = [dict(WAVES[1], wave=str(i + 1), rows="100", green="60", red="30", no_verdict="10") for i in range(60)]
        waves.append(dict(WAVES[1], wave="61", rows="10", green="9", red="5", no_verdict="3"))  # sums past rows
        return {
            "systems": sp.systems_svg(big), "left": sp.left_svg(big, themes),
            "regress": sp.regress_svg(waves), "longest": longest,
        }

    def test_long_rows_and_many_waves_stay_inside_the_image(self):
        for name, image in self.stress_svgs().items():
            if name == "longest":
                continue
            height = int(re.search(r'viewBox="0 0 \d+ (\d+)"', image).group(1))
            for x, y, w in re.findall(r'<rect x="([\d.]+)" y="(-?[\d.]+)" width="([\d.]+)"', image)[1:]:
                self.assertGreaterEqual(float(y), 0, name)
                self.assertLessEqual(float(x) + float(w), sp.WIDTH - sp.PAD + 1, name)
            for x, y in re.findall(r'<text x="(-?[\d.]+)" y="(-?[\d.]+)"', image):
                self.assertTrue(0 <= float(x) <= sp.WIDTH - sp.PAD, (name, x))
                self.assertTrue(0 <= float(y) <= height, (name, y))

    def test_a_long_system_row_wraps_and_keeps_every_mark(self):
        image = self.stress_svgs()["systems"]
        missing = len([i for i in range(70) if i % 3 == 0])
        self.assertEqual(image.count('class="proved"'), 70 - missing + 1)
        self.assertEqual(image.count('class="missing"'), missing + 1)
        self.assertGreater(len(set(re.findall(r'<rect x="[\d.]+" y="([\d.]+)"', image))), 3)  # wrapped lines

    def test_waves_past_the_limit_are_cut_with_a_note_and_never_overlap(self):
        image = self.stress_svgs()["regress"]
        self.assertIn("in the table", image)
        xs = [float(x) for x in re.findall(r'<rect x="([\d.]+)" y="[\d.]+" width="[\d.]+" height="[\d.]+" class="pass"', image)]
        widths = {float(w) for w in re.findall(r'width="([\d.]+)" height="[\d.]+" class="pass"', image)}
        cols = sorted({x for x in xs})
        pitch = min(b - a for a, b in zip(cols, cols[1:]) if b - a > 0.01)
        self.assertLessEqual(max(widths), pitch)
        self.assertEqual(image.count('class="t xs" text-anchor="middle"'), (sp.MAX_WAVES + 1) // 2)

    def test_a_wave_that_sums_past_its_rows_fits_the_plot(self):
        w = dict(WAVES[1], rows="10", green="9", red="5", no_verdict="3")
        image = sp.regress_svg([w])
        for y in re.findall(r'<rect x="[\d.]+" y="(-?[\d.]+)"', image):
            self.assertGreaterEqual(float(y), 0)

    def test_a_long_label_ends_in_an_ellipsis_inside_its_column(self):
        longest = max(THEMES.values(), key=len)
        for label in (longest, "x" * 40, "3.1 " + "y" * 60):
            cut = sp.fit_label(label, 220)
            self.assertLessEqual(len(cut) * 12 * sp.LABEL_EM, 220)
        self.assertTrue(sp.fit_label("x" * 40, 220).endswith("\u2026"))
        self.assertEqual(sp.fit_label("short", 220), "short")
        image = sp.left_svg([row("A", "missing", "n", theme="3.1")], dict(THEMES, **{"3.1": "T" * 40}))
        self.assertIn("\u2026", image)
        self.assertNotIn("T" * 40, image)

    def test_the_headline_and_the_latest_wave_are_separate_paragraphs(self):
        text = sp.readme(sample(), WAVES, THEMES, "abc1234")
        self.assertIn("not counted.\n\nLatest client wave:", text)

    def test_the_root_size_equals_the_view_box(self):
        for image in self.all_svgs():
            root = re.search(r"<svg [^>]*>", image).group(0)
            w, h = re.search(r'width="(\d+)"', root), re.search(r'height="(\d+)"', root)
            self.assertEqual(re.search(r'viewBox="0 0 (\d+) (\d+)"', root).groups(), (w.group(1), h.group(1)))
            self.assertEqual(int(w.group(1)), sp.WIDTH)

    def test_the_overall_chart_draws_one_mark_per_counted_feature(self):
        rows = sample()
        image = sp.overall_svg(rows)
        counts = sp.group_counts(rows)
        self.assertEqual(sum(counts.values()), sp.headline(rows)["counted"])
        # The legend draws one more mark per group.
        for key in ("proved", "built", "unknown", "missing"):
            self.assertEqual(image.count(f'class="{key}"'), counts[key] + 1, key)
        self.assertEqual(image.count('class="part-o"'), counts["part"] + 1)
        self.assertEqual(image.count('class="part-f"'), counts["part"] + 1)

    def test_a_missing_feature_is_never_hidden(self):
        rows = sample() + [row(f"M{i}", "missing", "nothing", theme="3.1") for i in range(5)]
        counts = sp.group_counts(rows)
        self.assertEqual(sp.overall_svg(rows).count('class="missing"'), counts["missing"] + 1)
        self.assertEqual(sp.left_svg(rows, THEMES).count('class="missing"'), counts["missing"] + 1)

    def test_every_wave_has_one_label_and_a_marker_when_not_full(self):
        image = sp.regress_svg(WAVES)
        for w in WAVES:
            self.assertEqual(image.count(f'class="t xs" text-anchor="middle">{w["wave"]}</text>'), 1)
        self.assertEqual(image.count(">p</text>"), 1)
        self.assertEqual(image.count(">r</text>"), 0)
        more = WAVES + [dict(WAVES[1], wave="3", scope="rerun")]
        self.assertEqual(sp.regress_svg(more).count(">r</text>"), 1)

    def test_the_readme_orders_its_sections_and_closes_the_long_lists(self):
        text = sp.readme(sample(), WAVES, THEMES, "abc1234")
        heads = re.findall(r"^## (.+)$", text, re.M)
        self.assertEqual(heads[:5], [
            "What is left, by theme", "By system", "Client regression waves",
            "Every feature, by system", "Parked",
        ])
        self.assertEqual(heads[-1], "How to update this page")
        self.assertLess(text.index("overall.svg"), text.index("## What is left, by theme"))
        # The per-theme lists stay open.
        self.assertNotIn("<details>", text[text.index("## What is left, by theme"):text.index("## By system")])
        every = text[text.index("## Every feature, by system"):text.index("## Parked")]
        self.assertEqual(every.count("<details>"), every.count("</details>"))
        self.assertEqual(every.count("<details>"), len({r["system"] for r in sample() if r["state"] != "parked"}))
        self.assertNotIn("###", every)
        for table in ("| system |", "| wave |"):
            at = text.index(table)
            self.assertGreater(text.rfind("<details>", 0, at), text.rfind("</details>", 0, at))
            self.assertIn("</details>", text[at:])
        self.assertNotIn("``", text)  # an empty sha prints nothing

    def test_a_system_lists_every_row_it_has(self):
        text = sp.readme(sample(), WAVES, THEMES, "abc1234")
        every = text[text.index("## Every feature, by system"):text.index("## Parked")]
        for name in ("One", "Two", "Three", "Four", "Five", "Six", "Seven"):
            self.assertIn(f"] {name}:", every)
        self.assertNotIn("] Eight:", every)

    def test_the_readme_says_what_the_table_says(self):
        text = sp.readme(sample(), WAVES, THEMES, "abc1234")
        self.assertIn("**29% proved** (2 of 7", text)
        self.assertIn("**43% built** (3 of 7", text)
        self.assertIn("- [x] One", text)
        self.assertIn("- [ ] Six", text)
        self.assertIn("### 3.2 Build things", text)
        self.assertIn("- Eight: owner", text)
        self.assertNotIn("#7", text)
        self.assertIn("Stopped early", text)

    def test_issues_render_only_with_eve_issues_url(self):
        old = os.environ.pop("EVE_ISSUES_URL", None)
        try:
            self.assertEqual(sp.issue_text("#7, #8"), "")
            os.environ["EVE_ISSUES_URL"] = "https://tracker.invalid/issues/"
            self.assertEqual(sp.issue_text("#7, #8"),
                             "[#7](https://tracker.invalid/issues/7), [#8](https://tracker.invalid/issues/8)")
            self.assertIn("(https://tracker.invalid/issues/7)", sp.readme(sample(), WAVES, THEMES, "abc1234"))
        finally:
            os.environ.pop("EVE_ISSUES_URL", None)
            if old is not None:
                os.environ["EVE_ISSUES_URL"] = old

    def test_an_open_row_needs_a_theme(self):
        self.assertTrue(sp.validate([row("Odd", "missing", "nothing")], KNOWN, THEMES))

    def test_two_issues_are_allowed(self):
        self.assertEqual(sp.validate([row(issue="#1, #2")], KNOWN, THEMES), [])

    def test_a_row_with_no_theme_is_listed_as_unplanned(self):
        rows = [row("Odd", "missing", "nothing")]
        self.assertIn(sp.NO_THEME, sp.readme(rows, [], THEMES, "abc1234"))

    def test_nothing_is_left_when_all_is_proved(self):
        self.assertEqual(sp.left_rows([row()]), [])


class Tables(unittest.TestCase):
    def make_root(self, d, tsv):
        os.makedirs(os.path.join(d, "docs/status"))
        os.makedirs(os.path.join(d, "docs/plans"))
        os.makedirs(os.path.join(d, "tools/client-ci/scenarios"))
        with open(os.path.join(d, "tools/client-ci/scenarios/fci_alpha.py"), "w", encoding="utf-8"):
            pass
        with open(os.path.join(d, "docs/plans/master-plan.md"), "w", encoding="utf-8") as f:
            f.write("### 3.1 Prove things\n")
        with open(os.path.join(d, "docs/status/themes.tsv"), "w", encoding="utf-8") as f:
            f.write("# themes\n3.1\tProve things\n")
        with open(os.path.join(d, "docs/status/progress.tsv"), "w", encoding="utf-8") as f:
            f.write("# checked-at abc1234\n" + "\t".join(sp.COLUMNS) + "\n" + tsv)
        with open(os.path.join(d, "docs/status/waves.tsv"), "w", encoding="utf-8") as f:
            f.write("\t".join(sp.WAVE_COLUMNS) + "\n1\t\t\t1\t1\t0\t0\tfull\t\n")

    GOOD = "Space\tOne\tclient-proved\tfci_alpha W1\t\t\t\n"

    def test_check_goes_red_then_green_then_red_on_a_change(self):
        with tempfile.TemporaryDirectory() as d:
            self.make_root(d, self.GOOD)
            self.assertEqual(sp.main(["--check"], d), 1)
            self.assertEqual(sp.main([], d), 0)
            self.assertEqual(sp.main(["--check"], d), 0)
            with open(os.path.join(d, "docs/status/progress.tsv"), "a", encoding="utf-8") as f:
                f.write("Space\tTwo\tmissing\tnothing\t\t3.1\t\n")
            self.assertEqual(sp.main(["--check"], d), 1)

    TQ = ("# invented\n" + "\t".join(["build", "line", "tier", "seen_utc", "seen_by", "imported_utc", "provisional_utc",
          "served_utc", "pinned_utc", "retired_utc", "issue", "note"]) + "\n"
          "9000001\tLX\tT1\t2000-01-01T00:00:00Z\tnotes\t-\t-\t2000-01-01T05:00:00Z\t2000-01-01T06:00:00Z\t-\t-\t\n")

    def test_the_tracking_tq_block_is_in_the_page_when_the_table_exists(self):
        with tempfile.TemporaryDirectory() as d:
            self.make_root(d, self.GOOD)
            self.assertEqual(sp.main([], d), 0)
            page = os.path.join(d, "docs/status/README.md")
            self.assertNotIn("Tracking TQ", open(page, encoding="utf-8").read())
            with open(os.path.join(d, "docs/status/tq-builds.tsv"), "w", encoding="utf-8") as f:
                f.write(self.TQ)
            self.assertEqual(sp.main(["--check"], d), 1)  # the page is stale without the block
            self.assertEqual(sp.main([], d), 0)
            self.assertEqual(sp.main(["--check"], d), 0)
            text = open(page, encoding="utf-8").read()
            self.assertIn("## Tracking TQ", text)
            self.assertIn("9000001 (LX)", text)
            self.assertNotIn("tracker not asked", text)  # reproducible: the page never asks the tracker
            self.assertLess(text.index("## By system"), text.index("## Tracking TQ"))
            self.assertLess(text.index("## Tracking TQ"), text.index("## Client regression waves"))

    def test_a_malformed_tq_table_fails_the_page(self):
        with tempfile.TemporaryDirectory() as d:
            self.make_root(d, self.GOOD)
            with open(os.path.join(d, "docs/status/tq-builds.tsv"), "w", encoding="utf-8") as f:
                f.write("nonsense\n")
            self.assertNotEqual(sp.main([], d), 0)

    def test_audit_without_var_skips_green(self):
        with tempfile.TemporaryDirectory() as d:
            self.make_root(d, self.GOOD)
            self.assertEqual(sp.main(["--audit", "--var", os.path.join(d, "var")], d), 0)

    def test_audit_no_stamp_leaves_the_table(self):
        with tempfile.TemporaryDirectory() as d:
            self.make_root(d, self.GOOD)
            os.makedirs(os.path.join(d, "tools/client-ci"), exist_ok=True)
            with open(os.path.join(d, "tools/client-ci/regress.list"), "w", encoding="utf-8") as f:
                f.write("fci_alpha\n")
            os.makedirs(os.path.join(d, "var/regress-w1"))
            with open(os.path.join(d, "var/regress-w1/regress.tsv"), "w", encoding="utf-8") as f:
                f.write("fci_alpha\t0\n")
            path = os.path.join(d, "docs/status/progress.tsv")
            with open(path, encoding="utf-8") as f:
                before = f.read()
            sp.main(["--audit", "--no-stamp", "--var", os.path.join(d, "var")], d)
            with open(path, encoding="utf-8") as f:
                self.assertEqual(f.read(), before)
            with open(os.path.join(d, "var/regress-w1/regress.tsv"), "a", encoding="utf-8") as f:
                f.write("fci_orphan\t0\n")
            self.assertEqual(sp.main(["--audit", "--no-stamp", "--var", os.path.join(d, "var")], d), 1)

    # --- the landing form: --audit --since BASE (gate-analysis step 7) ----------------------

    def git_root(self, d, tsv):
        """A root that is a git repo with one commit, a red verdict for fci_alpha in var/."""
        self.make_root(d, tsv)
        with open(os.path.join(d, "tools/client-ci/regress.list"), "w", encoding="utf-8") as f:
            f.write("fci_alpha\n")
        os.makedirs(os.path.join(d, "var/regress-w1"))
        with open(os.path.join(d, "var/regress-w1/regress.tsv"), "w", encoding="utf-8") as f:
            f.write("fci_alpha\t1\n")
        self.env = dict(GIT_CONFIG_GLOBAL=os.devnull, GIT_CONFIG_NOSYSTEM="1", GIT_AUTHOR_NAME="t",
                        GIT_AUTHOR_EMAIL="t@test.invalid", GIT_COMMITTER_NAME="t", GIT_COMMITTER_EMAIL="t@test.invalid")
        self.git(d, "init", "-q", "-b", "master")
        self.git(d, "add", "-A")
        self.git(d, "commit", "-q", "-m", "base")

    def git(self, d, *args):
        env = {k: v for k, v in os.environ.items() if not k.startswith("GIT_")}
        env.update(self.env)
        return subprocess.run(["git", "-C", d, *args], env=env, check=True, capture_output=True, text=True).stdout

    def audit_since(self, d, since="HEAD"):
        import contextlib
        import io
        buf = io.StringIO()
        keep = {k: os.environ.get(k) for k in self.env}
        os.environ.update(self.env)
        try:
            with contextlib.redirect_stdout(buf):
                rc = sp.main(["--audit", "--no-stamp", "--since", since, "--var", os.path.join(d, "var")], d)
        finally:
            for k, v in keep.items():
                if v is None:
                    os.environ.pop(k, None)
                else:
                    os.environ[k] = v
        return rc, buf.getvalue()

    def test_a_contradicted_row_the_range_did_not_touch_is_a_note_and_passes(self):
        with tempfile.TemporaryDirectory() as d:
            self.git_root(d, self.GOOD)
            rc, out = self.audit_since(d)
            self.assertEqual(rc, 0, out)
            self.assertIn("status-page: note: One: client-proved, but the newest verdict is red: fci_alpha (w1)", out)
            self.assertIn("status-page: 0 to look at", out)

    def test_a_contradicted_row_the_range_changed_still_fails(self):
        with tempfile.TemporaryDirectory() as d:
            self.git_root(d, self.GOOD)
            path = os.path.join(d, "docs/status/progress.tsv")
            with open(path, encoding="utf-8") as f:
                text = f.read()
            with open(path, "w", encoding="utf-8") as f:
                f.write(text.replace("fci_alpha W1", "fci_alpha W2"))
            self.git(d, "commit", "-qam", "touch the row")
            # the range is base..HEAD: measure from the first commit
            first = self.git(d, "rev-list", "--max-parents=0", "HEAD").strip()
            rc, out = self.audit_since(d, first)
            self.assertEqual(rc, 1, out)
            self.assertIn("One: client-proved, but the newest verdict is red", out)
            self.assertNotIn("note:", out)

    def test_a_new_row_counts_as_changed(self):
        rows = [row("Old"), row("New", state="client-proved", evidence="fci_alpha W2")]
        items = sp.audit_items(rows, KNOWN, {"fci_alpha": ("3", False)}, [])
        fail, notes = sp.split_findings(items, {"New"})
        self.assertEqual([t.split(":")[0] for t in fail], ["New"])
        self.assertEqual([t.split(":")[0] for t in notes], ["Old"])

    def test_a_regression_row_no_feature_cites_fails_whichever_rows_changed(self):
        items = sp.audit_items([row()], KNOWN, {"fci_alpha": ("2", True)}, ["fci_gamma"])
        fail, notes = sp.split_findings(items, set())
        self.assertEqual(fail, ["fci_gamma: a regression row no feature cites"])
        self.assertEqual(notes, [])

    def test_a_scenario_with_a_verdict_no_row_cites_is_a_note_in_the_landing_form(self):
        items = sp.audit_items([row()], KNOWN, {"fci_alpha": ("2", True), "fci_gamma": ("2", True)}, [])
        fail, notes = sp.split_findings(items, set())
        self.assertEqual(fail, [])
        self.assertEqual(len(notes), 1)
        # ... unless a row cited it at the base, or its file changed in the range
        fail, _ = sp.split_findings(items, sp.Changed(set(), {"fci_gamma"}, set()))
        self.assertEqual(len(fail), 1)
        fail, _ = sp.split_findings(items, sp.Changed(set(), set(), {"fci_gamma"}))
        self.assertEqual(len(fail), 1)

    UNCITED = "Space\tOne\tmissing\tnothing\t\t3.1\t\n"

    def uncite(self, d, base_tsv):
        """Base: `base_tsv`, no regress.list row, a verdict for fci_alpha. Then a commit that
        rewrites the row to cite nothing."""
        self.git_root(d, base_tsv)
        with open(os.path.join(d, "tools/client-ci/regress.list"), "w", encoding="utf-8") as f:
            f.write("# none\n")
        self.git(d, "commit", "-qam", "no regress row")
        self.first = self.git(d, "rev-parse", "HEAD").strip()

    def rewrite_row(self, d, tsv):
        path = os.path.join(d, "docs/status/progress.tsv")
        with open(path, encoding="utf-8") as f:
            head = f.read().split(sp.COLUMNS[0] + "\t")[0]
        with open(path, "w", encoding="utf-8") as f:
            f.write(head + "\t".join(sp.COLUMNS) + "\n" + tsv)
        self.git(d, "commit", "-qam", "rewrite the row")

    def test_a_scenario_a_commit_stopped_citing_fails_the_landing_audit(self):
        with tempfile.TemporaryDirectory() as d:
            self.uncite(d, self.GOOD)
            self.rewrite_row(d, self.UNCITED)
            rc, out = self.audit_since(d, self.first)
            self.assertEqual(rc, 1, out)
            self.assertIn("fci_alpha: a scenario with a verdict (w1) no feature cites", out)
            self.assertNotIn("note:", out)

    def test_a_scenario_nobody_cited_at_the_base_is_only_a_note(self):
        with tempfile.TemporaryDirectory() as d:
            self.uncite(d, self.UNCITED)
            rc, out = self.audit_since(d, self.first)
            self.assertEqual(rc, 0, out)
            self.assertIn("status-page: note: fci_alpha: a scenario with a verdict", out)

    def test_a_scenario_whose_file_changed_in_the_range_fails(self):
        with tempfile.TemporaryDirectory() as d:
            self.uncite(d, self.UNCITED)
            with open(os.path.join(d, "tools/client-ci/scenarios/fci_alpha.py"), "w", encoding="utf-8") as f:
                f.write("# edited\n")
            self.git(d, "commit", "-qam", "edit the scenario")
            rc, out = self.audit_since(d, self.first)
            self.assertEqual(rc, 1, out)

    def test_without_a_base_every_finding_fails(self):
        items = sp.audit_items([row()], KNOWN, {"fci_alpha": ("3", False)}, [])
        fail, notes = sp.split_findings(items, None)
        self.assertEqual((len(fail), notes), (1, []))

    def test_an_unreadable_base_makes_every_finding_fail(self):
        with tempfile.TemporaryDirectory() as d:
            self.git_root(d, self.GOOD)
            os.environ.update(self.env)
            try:
                self.assertIsNone(sp.changed_features(d, "no-such-ref"))
            finally:
                for k in self.env:
                    os.environ.pop(k, None)

    def test_a_short_row_is_refused(self):
        with tempfile.TemporaryDirectory() as d:
            self.make_root(d, "Space\tOne\n")
            self.assertEqual(sp.main([], d), 1)

    def test_two_builds_give_the_same_bytes(self):
        with tempfile.TemporaryDirectory() as d:
            self.make_root(d, self.GOOD)
            self.assertEqual(sp.build(d), sp.build(d))

    def test_waves_keep_a_note_and_never_empty_the_table(self):
        with tempfile.TemporaryDirectory() as d:
            self.make_root(d, self.GOOD)
            path = os.path.join(d, "docs/status/waves.tsv")
            with open(path, "w", encoding="utf-8") as f:
                f.write("\t".join(sp.WAVE_COLUMNS) + "\n1\t2000-01-01\tabc1234\t0\t0\t0\t0\trerun\tKept\n")
            with self.assertRaises(sp.Bad):
                sp.update_waves(d, os.path.join(d, "nowhere"))
            os.makedirs(os.path.join(d, "var/regress-wave1"))
            with open(os.path.join(d, "var/regress-wave1/regress.tsv"), "w", encoding="utf-8") as f:
                f.write("fci_alpha\t0\nfci_beta\t1\nfci_gamma\t245\n")
            sp.update_waves(d, os.path.join(d, "var"))
            rows, _ = sp.read_table(path, sp.WAVE_COLUMNS)
            self.assertEqual(
                [rows[0][c] for c in ("rows", "green", "red", "no_verdict", "scope", "note")],
                ["3", "1", "1", "1", "rerun", "Kept"],
            )


class TheRealPage(unittest.TestCase):
    def test_themes_match_the_plan_headings(self):
        plan = os.path.join(ROOT, "docs/plans/master-plan.md")
        if not os.path.exists(plan):
            self.skipTest("no master plan in this tree")
        with open(plan, encoding="utf-8") as f:
            headings = dict(re.findall(r"^### (3\.\d+) (.+)$", f.read(), re.M))
        self.assertEqual(sp.plan_themes(ROOT), headings)

    def test_the_page_is_current(self):
        files = sp.build(ROOT)  # raises on an unsound row
        self.assertEqual(sp.stale(ROOT, files), [], "run: python3 -I tools/status-page.py")


if __name__ == "__main__":
    unittest.main()
