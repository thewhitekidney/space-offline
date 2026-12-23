# -*- coding: utf-8 -*-
"""Proving Grounds results through the real client (progress.tsv row "Proving Grounds", #66: PG-3;
`proving/results.rs`, `proving.rs`, `proving/arena.rs`).

    THIS FILE RUNS INSIDE THE REAL EVE CLIENT, under Stackless Python 2.7.
    Nothing in the server build imports it.  Issue #66.  WRITTEN, NOT YET RUN on a client.

Two clients: `tools/client-ci.sh run fci_proving_results --with-second`.  The same duel as
`fci_proving_duel` (the pilot with the lower character id is A, the winner; the other is B,
the loser), with the results of the match read from the client's own `pvpFilamentSvc`.  It
needs a FRESH world: the rewards are paid once per pilot, so a pilot paid by an earlier run
cannot be paid again (a precondition says so).

Before the queue, both pilots call `pvpFilamentSvc.GetCharacterStatistics(info)` and wait for
the held statistics (rank 0 in a fresh world; the client then never asks again [V]
`pvpFilamentSvc.py:73-80`).  Then the duel steps (queue, arena, A kills B) and, every check
failing on what it names:

1. within 20 s of the match's end and with no new call, A's held statistics show wins one
   higher and rank >= 1, and B's show losses one higher and rank >= 1 (the server pushes
   them unasked, `proving::results::on_finished`);
2. A's `eventData.leaderboard` lists A above B (the board push);
3. A leaves by the conduit, runs `/pg award <scheduleID>` (the QA event never ends, so the
   GM pays it) and sees `OnRedeemingQueueUpdated`; `userSvc.GetRedeemTokens()` holds every
   item reward type of the event; `OnAccountChange` reports a higher wallet when the list
   has Kredits;
4. A docks (`/tr me <station>`), claims one item token with `ClaimRedeemTokens` and the
   hangar count of that type rises by the amount;
5. a second `/pg award` grants nothing; B, who has no win, is told by `/pg stats` that it
   has not been paid;
6. the texts of `rewardsHintID` and `rulesHintID` (`localization.GetByMessageID`) are said
   to the result log; no traceback in the client log.

Server-side, declared below: the `[proving] awarded` line, no `panicked at`, no `UNANSWERED`
for `pvpFilamentMgr`, `userSvc`, `slash` or `skillMgr`.

NOT here: free skill points (the server skips the bundle's skill point tokens until PG-3b
builds the points table), the end-of-event payout at the rollover (unit-tested), the clock's
end, a person's look at the window (`docs/guides/human-checks.md`).
[A]s: `eventData.leaderboard` being the list of entries as the push sends it, `/tr me
<station>` docking the pilot, `ClaimRedeemTokens(tokens, charID, False)` taking
`(tokenID, massTokenID)` pairs, `walletSvc.GetWealth` reading the wallet, both pilots
sharing one account (so a redeem token is not told apart by pilot).  Falsifiers: each check
names what it saw.
"""

EOCI_SCENARIO = 'fci_proving_results'

# Seconds to pass to `tools/client-ci.sh run fci_proving_results --timeout`.
EOCI_FCI_TIMEOUT_S = 2700

# SERVER-ARGS: --character Alice --character Bob
# SERVER-EXPECT: present  \[proving\] match .* win
# SERVER-EXPECT: present  \[proving\] awarded
# SERVER-EXPECT: absent  panicked at
# SERVER-EXPECT: absent  UNANSWERED (pvpFilamentMgr|userSvc|slash|skillMgr)

# PRELUDE -- byte-identical in every scenario in this directory, on purpose.
#
# The harness contract deploys exactly ONE file, `<name>.py`, into
# `c:\eve-logs\client-ci\`.  Nothing guarantees a shared library lands beside
# it, so a scenario that imported one could fail for a reason that has
# nothing to do with the thing it tests.  Every scenario is therefore
# self-contained and this block is copied verbatim.
# `tools/client-ci/scenarios/_prelude.py` is the canonical copy; if you change
# it, change it in all of them -- `docs/lanes/ci-scenarios.md` section 6.
#
# Why the whole scenario lives inside one function:
#   `execfile(path)` called from inside a *function* frame -- which is what
#   the planned trigger is (`crate::pycode` emits a code object whose body
#   execfiles the scenario) -- runs the file with `locals() is not globals()`.
#   Module-level `def`s then land in that frame's locals, and a sibling
#   function looking the other up through *globals* gets a NameError.  Putting
#   every helper and the body itself inside one function turns those into
#   closure lookups, which work under `/execfile`, under `exec` with a
#   separate locals mapping, and at true module level alike.
# ---------------------------------------------------------------------------

def eoci_main(EOCI_NAME):
    import os
    import sys
    import traceback

    OUTDIR = 'C:\\eve-logs\\client-ci'

    checks = []

    # -- output ------------------------------------------------------------

    def text(value):
        """`str()` that cannot itself raise and break the verdict file."""
        try:
            if isinstance(value, unicode):  # noqa: F821  (py2)
                return value.encode('ascii', 'replace')
            return str(value)
        except Exception:
            try:
                return repr(value)
            except Exception:
                return '<unprintable>'

    def jstr(value):
        """A JSON string literal.  Hand-rolled so nothing has to import."""
        src = value if isinstance(value, unicode) else text(value)  # noqa: F821
        out = ['"']
        for ch in src:
            o = ord(ch)
            if ch == '"':
                out.append('\\"')
            elif ch == '\\':
                out.append('\\\\')
            elif ch == '\n':
                out.append('\\n')
            elif ch == '\r':
                out.append('\\r')
            elif ch == '\t':
                out.append('\\t')
            elif o < 0x20 or o > 0x7E:
                out.append('\\u%04x' % o)
            else:
                out.append(ch)
        out.append('"')
        return ''.join(out)

    def check(name, ok, detail=''):
        """Record one assertion.  Never raises; a bad `detail` is survivable."""
        try:
            flag = bool(ok)
        except Exception:
            flag = False
        checks.append((text(name), flag, text(detail)))
        try:
            # live, so a scenario that never finishes still shows how far it got
            import log
            log.LogInfo('eve-offline client-ci [%s] live:' % EOCI_NAME,
                        '[%s] %s -- %s' % ('ok' if flag else 'FAIL', text(name), text(detail)[:200]))
        except Exception:
            pass
        return flag

    def say(message):
        """Best-effort line into the client's own log, for the failure case."""
        try:
            import log
            log.LogInfo('eve-offline client-ci [%s]:' % EOCI_NAME,
                        text(message))
        except Exception:
            pass

    def write_result(error):
        """Write the verdict.  Called from `finally`; must always succeed."""
        ok = error is None
        rows = []
        for (cname, cok, cdetail) in checks:
            ok = ok and cok
            rows.append('  {"name": %s, "ok": %s, "detail": %s}'
                        % (jstr(cname), 'true' if cok else 'false',
                           jstr(cdetail)))
        body = ('{"scenario": %s, "ok": %s,\n "checks": [\n%s\n ],\n'
                ' "error": %s}\n'
                % (jstr(EOCI_NAME),
                   'true' if ok else 'false',
                   (',\n').join(rows),
                   jstr(error) if error is not None else 'null'))
        try:
            os.makedirs(OUTDIR)
        except Exception:
            pass
        path = os.path.join(OUTDIR, '%s.json' % EOCI_NAME)
        try:
            f = open(path, 'wb')
            try:
                f.write(body)
                f.flush()
                try:
                    os.fsync(f.fileno())
                except Exception:
                    pass
            finally:
                f.close()
        except Exception:
            # The harness treats a missing file as its own diagnosis, so make
            # sure the client log carries the verdict as well.
            say('COULD NOT WRITE %s' % path)
        say('ok=%s checks=%d error=%s'
            % (ok, len(checks), 'yes' if error is not None else 'no'))
        for (cname, cok, cdetail) in checks:
            say('  [%s] %s -- %s' % ('ok' if cok else 'FAIL', cname, cdetail))
        if error is not None:
            say(error)
        return ok

    def quit_client(reason):
        """Exit the client, the way the client's own quit button does.

        **`blue.os.Quit()` -- which `docs/archive/plan-client-ci.md` section 3 names --
        does not exist in this build.**  The native call is
        `blue.os.Terminate(exitCode)` ("Terminates the process forcefully.",
        `|i:Terminate`), and the Python wrapper every caller uses is
        `bluepy.Terminate(exit_code, reason='')` (`bluepy/__init__.pyc:502`,
        reaching `blue.os.Terminate(exit_code)` at `:528`) [V].  That is what
        `carbonui/services/command.pyc:659` `_AppQuitGame` and
        `eve/client/script/ui/eveCommands.pyc:1254` `DoQuitGame` both call
        [V], and it fires `ProcessShutdown` and the atexit hooks on the way
        out, so a scenario exits the way a player quitting would.

        `log.Quit` (`logmodule/__init__.pyc:613`) reaches the same
        `bluepy.Terminate` at `:624` but dumps every tasklet's stack into the
        log first (`:616`), which is noise in the log the harness attaches to
        a failure -- so it is a fallback, not the first choice.
        """
        try:
            import bluepy
            bluepy.Terminate(0, text(reason))
            return 'bluepy.Terminate'
        except Exception:
            pass
        try:
            import blue
            blue.os.Terminate(0)
            return 'blue.os.Terminate'
        except Exception:
            pass
        try:
            import log
            log.Quit(text(reason))
            return 'log.Quit'
        except Exception:
            pass
        try:
            sys.exit(0)
        except SystemExit:
            raise
        except Exception:
            pass
        return 'none'

    # -- client access -----------------------------------------------------

    def builtin(name):
        """`session` and `sm` are installed as builtins by the client.

        `destiny_dump.py` reaches them this way for the same reason: the
        globals the trigger happens to run us under are not ours to assume.
        """
        try:
            return getattr(sys.modules['__builtin__'], name)
        except Exception:
            return None

    def sleep_ms(ms):
        """Yield to the client for `ms` wallclock milliseconds.

        Wallclock, not sim time: a scenario that has to survive a stalled
        simulation must not wait on the simulation's own clock.

        `blue.pyos.synchro.SleepWallclock(ms)` is the client's own name for it
        (`uthread/__init__.pyc:995`); `blue.synchro.SleepWallclock(ms)` is the
        same call reached through the shorter alias
        (`stationintrocinematic/client/cinematic_banner.pyc:123`); `SleepSim`
        is last because it is the wrong clock and is only better than not
        yielding at all (`michelle.pyc:508`).  All three take one argument,
        milliseconds [V].
        """
        import blue
        try:
            blue.pyos.synchro.SleepWallclock(int(ms))
            return True
        except Exception:
            pass
        try:
            blue.synchro.SleepWallclock(int(ms))
            return True
        except Exception:
            pass
        try:
            blue.pyos.synchro.SleepSim(int(ms))
            return True
        except Exception:
            return False

    def now_ms():
        """Wallclock milliseconds, or None if blue will not tell us.

        Blue keeps time in 100 ns units, so a difference divided by 10000 is
        milliseconds.  `blue.os.GetWallclockTimeNow` and
        `blue.os.GetWallclockTime` both exist in this build [V] (present in
        the decompiled tree); which one a given build prefers is [I], so both
        are tried.
        """
        import blue
        for getter in ('GetWallclockTimeNow', 'GetWallclockTime'):
            try:
                return getattr(blue.os, getter)() / 10000.0
            except Exception:
                continue
        return None

    def wait_for(predicate, timeout_ms=20000, step_ms=250):
        """Poll `predicate` until truthy.  Returns `(value, waited_ms)`.

        **`waited_ms` is measured, not counted.**  This used to return the sum
        of the `step_ms` values it had asked for, which is not the time that
        passed: `sleep_ms` yields to the client's own scheduler, and when the
        client is busy -- loading the destination scene during a warp, most
        obviously -- a requested 250 ms can take very much longer.  Every
        "after N ms" the suite printed was therefore a number the scenario had
        asked for rather than one it had observed.

        That is not cosmetic.  `throttle_and_warp` reported a ship travelling
        8,886,218 m with a peak of 3.9e9 m/s "in 3000 ms", and those three
        figures cannot all be true at once: our own warp model (a capsule at
        4.0 AU/s) puts a ship ~163 km along and at ~651 km/s three seconds in.
        The distance and the speed were real; the 3000 ms was not, so the
        check passed while carrying a number that could not be right.  A test
        that reports a quantity it did not measure can agree with a broken
        server as easily as a working one.

        The timeout is now honest too, which is a behaviour change: it is real
        elapsed time, so a client that stalls for longer than `timeout_ms`
        gives up instead of polling on past it.  The poll count comes back in
        the detail so a stall is visible rather than merely slow.

        A predicate that raises counts as "not yet", which is what every
        "that service is not up" case looks like from in here.
        """
        started = now_ms()
        counted = 0
        polls = 0
        while True:
            try:
                value = predicate()
            except Exception:
                value = None
            polls += 1
            if started is None:
                elapsed = counted
            else:
                here = now_ms()
                elapsed = counted if here is None else (here - started)
            if value:
                return value, int(elapsed)
            if elapsed >= timeout_ms:
                return None, int(elapsed)
            sleep_ms(step_ms)
            counted += step_ms

    def get_michelle():
        """`sm.GetService('michelle')` -- michelle.pyc:87 `GetMichelle` [V]."""
        sm = builtin('sm')
        if sm is None:
            return None
        return sm.GetService('michelle')

    def undock(timeout_ms=60000):
        """Leave the station, if we are in one.  `(ok, detail)`.

        **Nothing else undocks us.**  The harness logs in with
        `/autoSelectCharacter:0`, which lands the character in the station it
        was last in -- and every scenario that reads a ballpark needs to be in
        space, because there is no ballpark in a hangar.  The first real
        unattended run failed on exactly this: five checks green, and
        `session.solarsystemid = None, session.stationid = 60012526`.

        `sm.GetService('station')` is `StationSvc`, `__guid__ = 'svc.station'`
        (`eve/client/script/ui/station/base.pyc:43`) [V], and `UndockAttempt`
        (`:563`) is the client's own entry point -- the one a player's click
        reaches.  It is `self._DoUndockAttempt(False, True, shipID)` [V].

        **It does not prompt.**  With `observedSuppressed` false the body runs
        straight through `GetOnlineModules`, `space.PrioritizeLoadingForIDs`
        and then `sessionMgr.PerformSessionChange('undock', shipsvc.Undock,
        shipID)` (`:580-586`) [V].  The contraband question at `:597` is in
        the *exception* path, raised by the server, and ours answers `Undock`
        with `None`.  That matters here more than it would in a UI: a dialog
        nobody can click is an unattended run that hangs until its timeout.

        The return value of `Undock` is not the answer either -- the call site
        `POP_TOP`s it.  What takes the client out of the station is the
        session change that travels with it, so this waits for
        `session.solarsystemid` to appear rather than for the call to return.
        """
        sess = builtin('session')
        if sess is None:
            return False, 'no session to undock'
        if not getattr_safe(sess, 'stationid'):
            return True, 'already in space (session.stationid is unset)'
        sm = builtin('sm')
        if sm is None:
            return False, 'no sm to reach svc.station through'
        ship_id = getattr_safe(sess, 'shipid')
        if not ship_id:
            return False, 'session.shipid is unset; nothing to undock'
        # **Retried, because this scenario runs earlier than any human ever
        # clicks.**  The trigger fires from `GetSettingsInfo`, and the first
        # real run raised `KeyError: 100000001` out of
        # `clientDogmaIM.GetDogmaLocation().GetOnlineModules(shipID)` --
        # `_DoUndockAttempt`'s first statement (`base.pyc:580`) -- because the
        # client logs `BaseDogmaLocation::_InstantiateDogmaItem 100000001`
        # about 3,300 log lines *after* the scenario starts.  Nothing is
        # wrong with the server: a player clicks seconds later, by which time
        # the dogma location holds their ship.
        #
        # Retrying rather than waiting on that one precondition is deliberate.
        # The precise thing that is not ready yet is an implementation detail
        # of a path we do not own, and a scenario that waits on the wrong one
        # hangs for its whole timeout and blames the wrong thing.
        last = None
        deadline_steps = max(1, int(timeout_ms / 500))
        for _attempt in range(deadline_steps):
            try:
                sm.GetService('station').UndockAttempt(ship_id)
                last = None
                break
            except Exception, e:
                # The type matters more than the message here: the first run
                # reported `raised: 100000001`, which is a `KeyError`'s key
                # and reads like nonsense on its own.
                last = '%s: %s' % (e.__class__.__name__, text(e))
                sleep_ms(500)
        if last is not None:
            return False, ('UndockAttempt(%s) still raising after %s ms -- %s'
                           % (text(ship_id), text(timeout_ms), last))
        # The session object is replaced on a session change, so re-read it
        # rather than closing over the one we started with.
        def in_space():
            s = builtin('session')
            return s is not None and getattr_safe(s, 'solarsystemid')
        ssid, waited = wait_for(in_space, timeout_ms=timeout_ms)
        if not ssid:
            return False, ('still docked %s ms after UndockAttempt(%s)'
                           % (text(waited), text(ship_id)))
        # The SERVER puts the ship in its roster when the ballpark binds, and
        # a GM command or a module activation sent before that answers 'not in
        # space' ('Modules can only be activated in space', '/whjump: you are
        # not in space') [V: run 2026-10-28].  So undock() returns when the
        # ego ball is in the park, not when the session says so.
        park, ego = get_ego_ball(timeout_ms=timeout_ms)
        if ego is None:
            return False, ('solarsystemid %s after %s ms but no ego ball in the park'
                           % (text(ssid), text(waited)))
        return True, 'undocked into solarsystemid %s after %s ms (ego ball in the park)' % (
            text(ssid), text(waited))

    def get_ballpark(timeout_ms=120000):
        """The live client-side ballpark, polled rather than waited on.

        `michelle.GetBallpark()` returns `self.__bp` only once
        `michelle.bpReady` is true (`michelle.pyc:484`) [V].  The blocking
        form, `GetBallpark(doWait=True)`, spins `WaitForBallpark` -- 30 x
        `blue.pyos.synchro.SleepSim(1000)` (`michelle.pyc:502-508`) [V] -- on
        the *simulation* clock, so it is polled on the wallclock here instead:
        if the simulation is not advancing, the client's own loop is the thing
        that hangs.
        """
        mich = get_michelle()
        if mich is None:
            return None
        park, _waited = wait_for(lambda: mich.GetBallpark(),
                                 timeout_ms=timeout_ms)
        return park

    def get_ego_ball(timeout_ms=120000):
        """`(park, ball)` once the ego ball is really in the park.

        **`bpReady` is not "there are balls".**  `Michelle.AddBallpark` sets
        `bpReady = False` at `michelle.pyc:444` and `True` at `:460`,
        immediately after `self.__bp.Start()` at `:459` and before any ball
        has been added -- and `Park.__init__` starts with `slimItems = {}`
        (`:1019`) [V].  So every scenario that reads the ego ball has to wait
        for the ball, not for the park.

        `ballpark.ego` is the ego ball's id and `ballpark.GetBall(id)` is
        `self.balls.get(id, None)` (`michelle.pyc:1888`) [V]; this is the
        same pair `Michelle.GetMyPosition` uses (`:591-598`) [V].
        """
        park = get_ballpark(timeout_ms=timeout_ms)
        if park is None:
            return None, None

        def probe():
            ego = park.ego
            if not ego:
                return None
            return park.GetBall(ego)

        ball, _waited = wait_for(probe, timeout_ms=timeout_ms)
        return park, ball

    def fmt(value, places=1):
        """A number for a human to read inside a `detail` string."""
        try:
            return ('%%.%df' % places) % float(value)
        except Exception:
            return text(value)

    def getattr_safe(obj, name, default=None):
        try:
            return getattr(obj, name, default)
        except Exception:
            return default

    # -- the scenario ------------------------------------------------------

    # -- fci block: shared helpers of the f-ci scenarios --------------------
    # THIS BLOCK IS BYTE-IDENTICAL IN EVERY f-ci SCENARIO.  The canonical copy
    # is `tools/client-ci/fci-block.txt`; edit that and run
    # `python3 -I tools/client-ci/sync-fci.py` (`--check` for the gate).  It is
    # copied, not imported, for the reason the prelude is: the harness deploys
    # exactly one file per scenario.  What it adds to the prelude: GM slash
    # commands from inside the client, calls on server services, the client's
    # own log read for tracebacks, a window census, and system picking from
    # the client's own map data.  Every client API named here is [I] or [A]
    # unless a line says [V]; a route that does not exist fails ITS OWN check
    # with the route's name in the detail, never the whole scenario.

    LOG_DIR = 'C:\\eve-logs'
    LOG_CAP = 6 * 1024 * 1024
    PARAMS_FILE = 'C:\\eve-logs\\client-ci\\fci.params'

    def safe(fn, *args, **kw):
        """`(ok, value)`.  Never raises; a failure's value is `Type: message`."""
        try:
            return True, fn(*args, **kw)
        except Exception as e:
            return False, '%s: %s' % (e.__class__.__name__, text(e))

    def get_svc(name):
        """A client service by name, preferring the running instance."""
        sm = builtin('sm')
        if sm is None:
            return None
        try:
            s = sm.GetServiceIfRunning(name)
            if s is not None:
                return s
        except Exception:
            pass
        try:
            return sm.GetService(name)
        except Exception:
            return None

    def rcall(service, method, *args):
        """`(ok, value)`: one call on a SERVER service, `sm.RemoteSvc(name)`.

        The same route the client's own services use (every row of
        `findings/client-calls.tsv` with kind `remotesvc`).  The reply is
        decoded by the client's own marshal, so a reply shape the client
        cannot read is a failure here exactly as it would be on screen.
        """
        sm = builtin('sm')
        if sm is None:
            return False, 'no sm'
        return safe(lambda: getattr(sm.RemoteSvc(service), method)(*args))

    def rcall_kw(service, method, args, kwargs):
        """`rcall` with keyword arguments (`GetCashBalance(1, accountKey=...)`)."""
        sm = builtin('sm')
        if sm is None:
            return False, 'no sm'
        return safe(lambda: getattr(sm.RemoteSvc(service), method)(*args, **kwargs))

    def uniq(n=4):
        """A short base-36 suffix, so a re-run in a persisted world does not
        collide with a name or ticker the last run took."""
        import random
        import time
        digits = '0123456789abcdefghijklmnopqrstuvwxyz'
        rng = random.Random(int(time.time() * 1000) % 2147483647)
        return ''.join([digits[rng.randint(0, 35)] for _i in range(n)])

    def gm(line):
        """`(ok, reply_text)`: a GM slash command, sent to the SERVER.

        `sm.RemoteSvc('slash').SlashCmd(line)` [V] (`docs/reference/session-roles.md`
        :445); the client's own `/createitem` and friends reach the server the
        same way, and the reply is the string the console would print.  The
        session needs the GM role, which the sandbox grants.
        """
        ok, value = rcall('slash', 'SlashCmd', line)
        # `/bots` and `/world` answer as a raised CustomInfo on purpose
        # [V service/gm.rs visible_reply]: the client shows the reply as an
        # info box.  That is a success, not a failure.  A real refusal is
        # still caught by the `forbid` lists ('no eve-bots', 'dev server').
        if not ok and 'msg=CustomInfo' in text(value) \
                and line.split(' ')[0].lower() in ('/bots', '/world'):
            ok = True
        return ok, text(value)

    def grant_and_settle(name_or_id, type_id, lvl):
        """`/giveskill`, then wait (<= 5 s) for a NEW `timeStamp` on that skill.

        The client's skill refresh (`skillsvc.py:174-200`) sets `timeStamp` on
        the skill it fetched (`:192`) and the server's `SkillInfo` carries no
        such field (`skill.rs:36-37`) [V], so a changed stamp means the handler
        is past its refetch yield.  Sending the next grant earlier lets two
        refreshes interleave.  The stamp before the grant is taken first: it
        survives until the next reset, and a stale one must not pass the wait.
        `skills.myskills` is None during a reset, hence `safe()`.  A timeout is
        said, never silent; the caller's own checks decide the verdict."""
        def stamp():
            sk_svc = get_svc('skills')
            ok, mine = safe(lambda: sk_svc.myskills) if sk_svc is not None else (False, None)
            if not ok or not isinstance(mine, dict):
                return None
            return getattr_safe(mine.get(type_id), 'timeStamp', None)
        prev = stamp()
        res = gm('/giveskill %s %s' % (text(name_or_id), text(lvl)))
        settled, waited = wait_for(
            lambda: stamp() is not None and stamp() != prev, timeout_ms=5000)
        if not settled:
            say('grant_and_settle: no new timeStamp for skill %s after %s ms'
                % (text(type_id), text(waited)))
        return res

    def gm_check(name, line, expect=None, forbid=None):
        """`gm(line)` as a check.  `expect` and `forbid` are lists of
        lower-case substrings of the reply.  Returns `(ok, reply)`."""
        ok, reply = gm(line)
        low = reply.lower()
        good = ok
        why = ''
        if good and expect:
            for e in expect:
                if e.lower() not in low:
                    good = False
                    why = ' [missing %r]' % e
                    break
        if good and forbid:
            for f in forbid:
                if f.lower() in low:
                    good = False
                    why = ' [found %r]' % f
                    break
        check(name, good, '%s -> %s%s' % (line, reply[:300], why))
        return good, reply

    def precondition(name, ok, detail=''):
        """A check that says the scenario could not even set up.  Same as
        `check`, named so a verdict reads 'could not set up' and not
        'the server is wrong'."""
        return check('PRECONDITION: ' + name, ok, detail)

    def shape(value, depth=0):
        """A short description of a reply: type, length, first keys."""
        try:
            if value is None:
                return 'None'
            kind = value.__class__.__name__
            if isinstance(value, (list, tuple)):
                return '%s[%d]' % (kind, len(value))
            if isinstance(value, dict):
                return 'dict{%d: %s}' % (len(value), text(sorted(value.keys())[:4]))
            for attr in ('header', 'lines'):
                if hasattr(value, attr):
                    try:
                        return '%s(%s=%s)' % (kind, attr, text(getattr(value, attr))[:100])
                    except Exception:
                        pass
            return '%s %s' % (kind, text(value)[:100])
        except Exception:
            return '<unprintable>'

    def rows_of(value):
        """The rows of a reply that may be a list, a dict, a Rowset (`.lines`)
        or a CRowset.  Returns a list (possibly empty), or None if unknown."""
        if value is None:
            return None
        if isinstance(value, (list, tuple)):
            return list(value)
        if isinstance(value, dict):
            return list(value.values())
        if getattr_safe(value, 'header') is not None:
            # a Rowset iterates as Row objects (rowset.py), which is how the
            # journal and the job board read it; `.lines` are bare lists
            try:
                return list(value)
            except Exception:
                pass
        lines = getattr_safe(value, 'lines')
        if lines is not None:
            return list(lines)
        try:
            return list(value)
        except Exception:
            return None

    # -- the client's own log: tracebacks and lines, since a mark ----------

    def client_log_path():
        try:
            import glob
            best = None
            best_t = -1
            for f in glob.glob(os.path.join(LOG_DIR, 'client-*.log')):
                try:
                    t = os.path.getmtime(f)
                except Exception:
                    continue
                if t > best_t:
                    best = f
                    best_t = t
            return best
        except Exception:
            return None

    def log_mark():
        """Where the newest client log ends now."""
        p = client_log_path()
        if p is None:
            return (None, 0)
        try:
            return (p, os.path.getsize(p))
        except Exception:
            return (p, 0)

    def log_since(mark):
        """`(text or None, detail)`: everything the client logged since `mark`.
        Waits a moment first: the client's log is buffered."""
        sleep_ms(1500)
        p, off = mark
        now = client_log_path()
        if p is None or now is None:
            return None, 'no client-*.log under %s' % LOG_DIR
        spans = [(p, off)] if p == now else [(p, off), (now, 0)]
        chunks = []
        for path, start in spans:
            try:
                f = open(path, 'rb')
                try:
                    f.seek(start)
                    chunks.append(f.read(LOG_CAP))
                finally:
                    f.close()
            except Exception as e:
                return None, 'cannot read %s: %s' % (path, text(e))
        blob = ''.join(chunks)
        return blob, '%d bytes of %s' % (len(blob), os.path.basename(now))

    def log_exceptions(blob, ignore=()):
        """`(count, first_three)`: the client brackets a Python traceback with
        `EXCEPTION #n` or `STACKTRACE #n` (`tools/client-log.sh --errors`)."""
        # the client's own watchdog warning while a scenario runs inside a
        # service call (xmpphandler/settingsSvc): not a fault of ours
        ignore = tuple(ignore) + (
            'Possible service deadlock detected',
            # the jail gives the client's CCP-side gateway nothing to answer
            # (docs/guides/jail.md): its own timeouts, not ours
            'GetEquippedForCharacterRequest', 'get goal definitions',
            'fetch definitions', 'SkillPlansErrorTimeout',
            'BluepyTasklet::_build_profile', 'SendClientStackTraceAlert',
            'Formatted exception info: | TimeoutException',
            # board_ship retries TryActivateShip until the client's ~9 s
            # session-change lockout has passed: each early call throws this
            # inside the client's MakeShipActive tasklet [V: client.log,
            # sessions.py:394 -- a refusal, nothing was changed]
            'PerformSessionChangeInProgress',
            # the jail has no route to a public-IP service (docs/guides/jail.md)
            'api.ipify.org',
            # more of the CCP-side gateway's timeouts (same cause, same jail)
            'TimeoutException', 'GoalMessengerError', 'unable to cache',
            'Exception in Error Logging', 'achievement_system', 'dailygoals',
            # a CCP UI localisation property with no handler, at login
            # (client.log _GetByMessageID 'min_value'): nothing we send
            "Failed to find the value for 'min_value'",
            # the station view reloading the PREVIOUS ship's model (the pod)
            # right after the board's session change: hangarView.py:505 ->
            # baseHangarBehaviours.py:63/148 -> clientDogmaLocation.py:442.
            # Seen on every board; the boarded ship works.  [A] a client race
            # -- falsifier: the pod missing from the hangar listing.
            'Dogma was unable to get invItem to load dogmaItem',
            # a loaded charge's sublocation prime builds blue.DBRow(sublocrd,
            # nine values) against our ELEVEN-column item descriptor
            # (service.rs item_columns: `singleton`/`stacksize` are physical
            # here, virtual in CCP's; docs/reference/dbrow.md Gap 4).  A warning, the
            # row is still made -- 801 of them in one fci_doc_3 run.  Known
            # server deviation, not a new fault: the run is not failed by it.
            'sequence is too short',
            # Build 3662168 gave the Neocom's Aura Guidance button this label
            # and shipped no such label: the client's own fault, once per login.
            "No label with name 'AuraGuidanceWnd'",
            # The gateway answers a content checkpoint 404 on purpose: there is
            # no CDN, and the client keeps its empty default data (gateway.rs).
            'fetchRequest for flatbuffer data raises Not Found(404)',
            # A session change (a /tr, a jump) swaps the ballpark under a
            # service that still holds the old one, which then asks the new
            # park for a ball that is not in it yet.  [A] a race at the swap --
            # falsifier: the ball still missing from the new park after the
            # scenario's wait for the ego ball.
            "'NoneType' object has no attribute 'SendMessageToItem'",
            # The camera reset on arrival, run before the new scene has a
            # camera.  [A] a fast client does it on a jump -- falsifier: a
            # camera stuck on the old system after the arrival.
            'Failed to reset camera',
            # The client's own Disconnect kills its receive tasklet while it
            # is in recv (xmppConnection.py 242, 445): 10058, then a
            # SystemError from that tasklet.  Chat logs in again.  [A] a race
            # in blue's socket -- falsifier: chat not connected after the
            # next login.
            'recv tasklet block failed',
            'xmppConnection.py(445) _receive_t')
        lines = blob.split('\n')
        heads = []
        n = 0
        for i in range(len(lines)):
            ln = lines[i]
            if 'EXCEPTION #' in ln or 'STACKTRACE #' in ln:
                # the whole record, up to its END line (the frames that name
                # the culprit can sit a dozen lines down)
                end = i + 1
                while end < len(lines) and end < i + 60 and \
                        'EXCEPTION END' not in lines[end] and 'STACKTRACE END' not in lines[end]:
                    end += 1
                block = ' | '.join([x.strip() for x in lines[i:end]])
                skip = False
                for ig in ignore:
                    if ig in block:
                        skip = True
                if skip:
                    continue
                n += 1
                if len(heads) < 3:
                    heads.append(block[:320])
        return n, heads

    def no_new_tracebacks(label, mark, ignore=()):
        """The check a human makes with `tools/client-log.sh --errors`.  It
        fails on an unreadable log too: 'could not look' is not 'all clear'."""
        blob, detail = log_since(mark)
        if blob is None:
            return check('client log has no new traceback: ' + label, False,
                         'COULD NOT READ THE LOG (%s)' % detail)
        n, heads = log_exceptions(blob, ignore)
        return check('client log has no new traceback: ' + label, n == 0,
                     '%d traceback(s) in %s%s'
                     % (n, detail, (' -- first: ' + ' ## '.join(heads)) if heads else ''))

    def log_lines_with(blob, needle, limit=3):
        out = []
        for ln in blob.split('\n'):
            if needle in ln:
                out.append(ln.strip()[:200])
                if len(out) >= limit:
                    break
        return out

    # -- windows ------------------------------------------------------------

    def window_names():
        """Class names (and window ids) of the open windows.  [A]: three routes,
        the first that answers wins."""
        names = []
        try:
            from carbonui.uicore import uicore
        except Exception:
            return names
        reg = getattr_safe(uicore, 'registry')
        wins = None
        for route in (lambda: reg.GetWindows(), lambda: reg.windows,
                      lambda: uicore.layer.main.children):
            ok, wins = safe(route)
            if ok and wins:
                break
            wins = None
        try:
            if isinstance(wins, dict):
                wins = list(wins.values())
            for w in (wins or []):
                names.append('%s:%s' % (w.__class__.__name__,
                                        text(getattr_safe(w, 'windowID'))))
        except Exception:
            pass
        return names

    def window_like(sub):
        sub = sub.lower()
        return [n for n in window_names() if sub in n.lower()]

    # -- the client's own map data, and the optional params file -----------

    def params():
        """`key=value` lines from PARAMS_FILE (the host may drop one beside
        the scenario to pin an id).  Empty when absent."""
        out = {}
        try:
            f = open(PARAMS_FILE, 'rb')
            try:
                for ln in f.read().split('\n'):
                    if '=' in ln and not ln.strip().startswith('#'):
                        k, v = ln.split('=', 1)
                        out[k.strip()] = v.strip()
            finally:
                f.close()
        except Exception:
            pass
        return out

    def map_systems(pred, limit=60):
        """Solar system ids from the CLIENT's static map data whose row passes
        `pred(row)`.  [A] `cfg.mapSystemCache` (id -> row with
        `securityStatus` and `factionID`); no id is written in this file."""
        cfg = builtin('cfg')
        out = []
        for route in (lambda: cfg.mapSystemCache,):
            ok, table = safe(route)
            if not ok or table is None:
                continue
            try:
                items = table.items() if hasattr(table, 'items') else list(table)
                for key, row in items:
                    ok2, good = safe(pred, row)
                    if ok2 and good:
                        out.append(int(key))
                        if len(out) >= limit:
                            return out
            except Exception:
                continue
        return out

    def type_ids_named(sub, limit=10, exact=False):
        """Type ids whose English name contains `sub` (equals it when `exact`),
        from the client's own `evetypes` (`cfg.invtypes` does not exist in this
        build: docs/reference/item-spawn.md 4.1 [V]).  Names come from the client.  The
        id -> lower-case name table is read once (about 50 k localisation
        lookups) and kept; `type_ids_named.note` says how that went."""
        out = []
        sub = sub.lower()
        import time
        table = getattr(type_ids_named, 'table', None)
        if table is None:
            table = []
            type_ids_named.note = 'no types'
            t0 = time.time()
            # the table is kept in a file beside the params, so only the first
            # scenario of a prefix pays for ~50 k localisation lookups
            # keyed by the client's build, so a client update never reads the
            # old build's names.  `boot` is NOT a builtin; it is `eveprefs.boot`
            # [V: autoexec.pyc does `str(boot.build)` after importing it from
            # eveprefs, and eveprefs/__init__.pyc defines it; census_cc.py reads
            # `boot.region` the same way].  An unreadable build gets its own
            # 'unknown' file, so it never reuses a keyed one.
            try:
                from eveprefs import boot as _boot
                bld = getattr_safe(_boot, 'build')
            except Exception:
                bld = None
            bld = ''.join([c for c in text(bld or 'unknown') if c.isalnum()]) or 'unknown'
            cache = os.path.join(os.path.dirname(PARAMS_FILE), 'typenames-%s.tsv' % bld)
            say('type-name cache file: %s' % cache)
            try:
                f = open(cache, 'rb')
                try:
                    for ln in f.read().split('\n'):
                        if '\t' in ln:
                            a, b = ln.split('\t', 1)
                            table.append((int(a), b))
                finally:
                    f.close()
                type_ids_named.note = '%d names from %s' % (len(table), cache)
            except Exception:
                table = []
            if not table:
                try:
                    evetypes = __import__('evetypes')
                    for tid in sorted(evetypes.GetAllTypeIDs()):
                        try:
                            table.append((int(tid), text(evetypes.GetEnglishName(tid)).lower()))
                        except Exception as e:
                            type_ids_named.note = 'GetEnglishName(%s): %s' % (tid, text(e)[:100])
                    type_ids_named.note = '%d names read in %.1f s' % (len(table), time.time() - t0)
                    try:
                        f = open(cache, 'wb')
                        try:
                            f.write('\n'.join(['%d\t%s' % (a, b.encode('utf-8') if isinstance(b, unicode) else b)
                                               for a, b in table]))
                        finally:
                            f.close()
                    except Exception:
                        pass
                except Exception as e:
                    type_ids_named.note = 'evetypes: ' + text(e)[:160]
            type_ids_named.table = table
        for tid, nm in table:
            if (nm == sub) if exact else (sub in nm):
                out.append(tid)
                if len(out) >= limit:
                    break
        return out

    def ship_items(flag=None):
        """`(ok, rows)`: the active ship's inventory (client `invCache`), the
        route `eve/devtools/script/svc_slash.py` itself uses.  [A]."""
        sess = builtin('session')
        inv = get_svc('invCache')
        if inv is None or sess is None or not getattr_safe(sess, 'shipid'):
            return False, 'no invCache or no ship'
        if flag is None:
            return safe(lambda: inv.GetInventoryFromId(sess.shipid).List())
        return safe(lambda: inv.GetInventoryFromId(sess.shipid).List(flag))

    def hangar_items():
        """`(ok, rows)`: the item hangar of the station we are docked in. [A]"""
        inv = get_svc('invCache')
        if inv is None:
            return False, 'no invCache'
        const = builtin('const')
        flag = getattr_safe(const, 'containerHangar', 10004)
        return safe(lambda: inv.GetInventory(flag).List())

    def count_type(rows, type_id):
        n = 0
        for r in (rows or []):
            if getattr_safe(r, 'typeID') == type_id:
                n += 1
        return n

    # -- items, ships, modules (all [A] routes; each says which one answered) --

    FLAG_HI0 = 27     # flagHiSlot0; med 19, low 11, rig 92 (slot flags)
    FLAG_DRONE_BAY = 87
    FLAG_MINING_HOLD = 134

    def dogma_loc():
        """`clientDogmaIM.GetDogmaLocation()` [V] (the prelude's `undock`
        cites it)."""
        d = get_svc('clientDogmaIM')
        if d is None:
            return None
        ok, loc = safe(lambda: d.GetDogmaLocation())
        return loc if ok else None

    def find_hangar_item(type_id, timeout_ms=15000):
        # A GM-created item reaches the client's hangar list a moment after
        # the slash answer (OnItemChange + OnInvalidateCacheForLocations are
        # handled on the client's own tasklets): poll, do not read once
        # [V: run 2026-10-28, fci_fighters -- rows grew 2,2,3,3,4,5 as the
        # scenario went through its types].
        def one():
            ok, rows = hangar_items()
            if not ok:
                return None
            for r in (rows or []):
                if getattr_safe(r, 'typeID') == type_id:
                    return r
            return None
        found, _w = wait_for(one, timeout_ms=timeout_ms, step_ms=500)
        ok, rows = hangar_items()
        if not ok:
            return None, 'hangar unreadable: %s' % text(rows)
        if found is not None:
            return found, '%d row(s) in the hangar' % len(rows or [])
        return None, 'type %s is not among the %d hangar row(s) after %d ms' % (
            text(type_id), len(rows or []), timeout_ms)

    def missing_skills_for(type_id):
        """`[(skillTypeID, level)]` the client says `type_id` still needs
        (`dogmaLocation.GetMissingSkills`, clientDogmaLocation.py:432 [V])."""
        d = dogma_loc()
        ok2, m = safe(lambda: d.GetMissingSkills(type_id))
        if not ok2 or not m:
            return []
        try:
            return list(m.items())
        except Exception:
            return [(k, 1) for k in m]

    def grant_skills_for(type_id):
        """GM-grant what `missing_skills_for` lists, then wait for the client
        to agree.  Fitting a module without them is allowed; ONLINING it is
        not (`OnlineHasSkillPrerequisites`) [V: run 2026-10-28].  Returns the
        list still missing."""
        for sk, lvl in missing_skills_for(type_id):
            ok3, nm = safe(lambda: __import__('evetypes').GetEnglishName(sk))
            if ok3 and nm:
                grant_and_settle(nm, sk, lvl)
        wait_for(lambda: not missing_skills_for(type_id), timeout_ms=10000)
        return missing_skills_for(type_id)

    def fit_module(type_id, flag):
        """Fit a hangar module into the active ship at slot `flag` by the
        client's own inventory `Add` (the drag-and-drop route).  `(ok, detail)`"""
        item, why = find_hangar_item(type_id)
        if item is None:
            return False, why
        sess = builtin('session')
        inv = get_svc('invCache')
        if inv is None or sess is None or not getattr_safe(sess, 'shipid'):
            return False, 'no invCache or no active ship'
        grant_skills_for(type_id)
        # the new ship's inventory moniker is not always bound the moment the
        # board returns (invCacheContainer.Add: 'NoneType' has no attribute
        # 'Add' on the first fit only) [V: run 2026-10-28]: retry a few times
        ok, v = False, None
        for _attempt in range(4):
            try:
                inv.GetInventoryFromId(sess.shipid).Add(
                    item.itemID, item.locationID, qty=1, flag=flag)
                ok, v = True, None
                break
            except Exception:
                ok, v = False, ' | '.join(traceback.format_exc().strip().split('\n')[-7:])
                sleep_ms(3000)
        if not ok:
            return False, 'inventory.Add raised %s' % text(v)[:700]
        fitted, waited = wait_for(
            lambda: count_type(ship_items(flag)[1] if ship_items(flag)[0] else [],
                               type_id) > 0, timeout_ms=10000)
        return bool(fitted), ('fitted item %s at flag %s (%s ms)' % (
            text(item.itemID), text(flag), text(waited))
            if fitted else 'Add returned but the ship shows nothing at flag %s'
            % text(flag))

    def module_item(type_id, flag):
        ok, rows = ship_items(flag)
        if not ok:
            return None
        for r in (rows or []):
            if getattr_safe(r, 'typeID') == type_id:
                return r
        return None

    def online_module(item_id):
        """`(ok, detail)`: `clientDogmaLocation.OnlineModule` [V], then wait
        for the godma item to read online."""
        loc = dogma_loc()
        if loc is None:
            return False, 'no dogma location'
        # a freshly fitted module reaches the client's dogma location a moment
        # after the inventory shows it (KeyError otherwise) [V: run 2026-10-28]
        wait_for(lambda: item_id in getattr_safe(loc, 'dogmaItems', {}), timeout_ms=10000)
        ok, v = safe(lambda: loc.OnlineModule(item_id))
        if not ok and 'EffectAlreadyActive2' not in text(v):
            return False, 'OnlineModule raised %s' % text(v)
        # EffectAlreadyActive2: the online effect already runs in the client
        # (the server onlines a module it fits); fall through and check godma

        def on():
            g = get_svc('godma')
            it = g.GetItem(item_id) if g is not None else None
            return bool(getattr_safe(it, 'isOnline'))
        up, waited = wait_for(on, timeout_ms=10000)
        return bool(up), 'godma isOnline after %s ms: %s' % (text(waited), text(bool(up)))

    def module_effect_name(item_id):
        g = get_svc('godma')
        ok, it = safe(lambda: g.GetItem(item_id))
        if not ok or it is None:
            return None
        ok, name = safe(lambda: it.defaultEffect.effectName)
        return name if ok else None

    def activate_module(item_id, target_id=None):
        """`(ok, detail)`.  The module button's route: `godma.GetStateManager().
        Activate(itemID, effectName, target, repeat)` [V: godma.py:1984, called
        by the module wrapper at :947].  NOT `dogmaLocation.Activate`, which
        takes an effectID and only starts the effect locally (clientDogmaLocation
        .py:392) -- the server never hears of it [V: run 2026-10-28, no heat]."""
        g = get_svc('godma')
        ok0, stm = safe(lambda: g.GetStateManager())
        eff = module_effect_name(item_id)
        if not ok0 or stm is None or eff is None:
            return False, 'no state manager (%s) or no default effect (%s)' % (
                text(stm), text(eff))
        okc, cat = safe(lambda: g.GetItem(item_id).defaultEffect.effectCategory)
        if target_id is None and okc and cat == 2:
            # a targeted effect (dgmEffTarget, category 2) needs its target
            # (DeniedActivateTargetNotPresent): the module button passes the
            # active target [V: shipmodulebutton.py:1260]
            tsvc = get_svc('target')
            ok5, tid = safe(lambda: tsvc.GetActiveTargetID())
            target_id = tid if ok5 and tid else None
        ok, v = safe(lambda: stm.Activate(item_id, eff, target_id, 1000))  # the module button's repeat (smb:1565): 0 is a ONE-SHOT
        if ok:
            return True, 'statemanager.Activate(itemID, effectName, target, repeat) took (effect %s)' % eff
        return False, 'statemanager.Activate raised %s' % text(v)[:160]

    def deactivate_module(item_id):
        g = get_svc('godma')
        ok0, stm = safe(lambda: g.GetStateManager())
        eff = module_effect_name(item_id)
        if not ok0 or stm is None or eff is None:
            return False, 'no state manager or default effect'
        ok, v = safe(lambda: stm.Deactivate(item_id, eff))
        return ok, 'statemanager.Deactivate(itemID, effectName): %s' % text(v)[:120]

    first_board_done = []

    def board_ship(type_id, timeout_ms=30000):
        """Make the hangar ship of `type_id` active, as a double-click does:
        `svc.station.TryActivateShip(invItem)` [V: svc_fittingspawner calls it].
        `(ok, detail)`; waits for `session.shipid` to become that ship."""
        say('board_ship: looking for type %s in the hangar' % text(type_id))
        item, why = find_hangar_item(type_id)
        say('board_ship: hangar says %s' % text(why))
        if item is None:
            return False, why
        st = get_svc('station')
        if st is None:
            return False, 'no station service'
        # TryActivateShip with missing skills OPENS A MODAL DIALOG
        # (prompt_missing_skill_requirements, station/base.py:210) and never
        # returns: the scenario thread hangs for ever [V: client.log
        # skill_requirement_dialog].  So give the skills first (GM), and
        # refuse to call when the client still sees any missing.
        def missing_skills():
            """None when the client cannot say (an exception, e.g. while its
            skill table reloads after a /giveskill): never read as 'none'."""
            d = dogma_loc()
            ok2, m = safe(lambda: d.GetMissingSkills(type_id))
            if not ok2:
                return None
            if not m:
                return []
            try:
                return list(m.items())
            except Exception:
                return [(k, 1) for k in m]

        def settle_skills():
            for sk, lvl in (missing_skills() or []):
                ok3, nm = safe(lambda: __import__('evetypes').GetEnglishName(sk))
                if ok3 and nm:
                    grant_and_settle(nm, sk, lvl)
            wait_for(lambda: missing_skills() == [], timeout_ms=10000)
            return missing_skills()
        check('board_ship: found the ship in the hangar', True, text(why))
        left = settle_skills()
        if left != []:
            return False, 'the client still sees missing skills %s' % text(left)
        # The client refuses a session change within ~9 s of the last one
        # (login's 'charsel'): eveSessionMgr "Too frequent session change
        # attempts", PerformSessionChangeInProgress thrown inside the
        # MakeShipActive tasklet [V: client.log, sessions.py PerformSelectiveSessionChange].
        # TryActivateShip itself returns normally, so one call is silently
        # lost when boarding comes straight after login.  Retry until it takes.
        import time as _t
        t0 = _t.time()
        n = 0
        if not first_board_done:
            # the first change after login's charsel: let the lockout pass
            # before the first call (later boards are 10 s+ apart anyway)
            first_board_done.append(1)
            sleep_ms(9000)

        def changed():
            s = builtin('session')
            return getattr_safe(s, 'shipid') == item.itemID
        while True:
            n += 1
            # every call, not just the first: a call with a skill missing
            # opens the modal dialog and the thread never returns
            left = settle_skills()
            if left != []:
                return False, 'the client sees missing skills before call %d: %s' % (n, text(left))
            say('board_ship: TryActivateShip call %d' % n)
            check('board_ship: TryActivateShip call %d (skills settled: %s)' % (n, text(left)), True,
                  'missing now: %s' % text(missing_skills()))
            ok, v = safe(lambda: st.TryActivateShip(item))
            say('board_ship: call %d returned %s' % (n, text(ok)))
            if not ok:
                return False, 'TryActivateShip raised %s' % text(v)
            up, waited = wait_for(changed, timeout_ms=min(4000, timeout_ms))
            if up or (_t.time() - t0) * 1000 > timeout_ms:
                break
        return bool(up), 'session.shipid == %s after %s s, %d call(s): %s' % (
            text(item.itemID), text(int(_t.time() - t0)), n, text(bool(up)))

    def wait_ship_item(type_id, flag, timeout_ms=15000):
        got, waited = wait_for(lambda: module_item(type_id, flag), timeout_ms=timeout_ms)
        return got, waited

    # -- flying: belts, rocks, approach, lock (the ballpark API the older
    #    scenarios already use is [V]; the targeting calls are [A]) ----------

    GROUP_ASTEROID_BELT = 9
    CATEGORY_ASTEROID = 25
    MODE_WARP = 3          # DSTBALL_WARP, as `modes()` reads it in the prelude users

    def const_of(name, default):
        return getattr_safe(builtin('const'), name, default)

    def slims_where(park, pred):
        """`[(ballID, slim)]` of the park's slim items passing `pred(slim)`."""
        out = []
        try:
            for ballid, slim in park.slimItems.items():
                ok, good = safe(pred, slim)
                if ok and good:
                    out.append((ballid, slim))
        except Exception:
            pass
        return out

    def dist_to(park, ball_id):
        ok, d = safe(lambda: park.GetSurfaceDist(park.ego, ball_id))
        return d if ok else None

    def warp_to(park, ball_id, timeout_ms=120000, min_range=0.0):
        """Warp the ego ship to a ball and wait until the warp is over.
        `(ok, detail)`.  `michelle.CmdWarpToStuff` is the route
        `throttle_and_warp` and `warp_blob` run for real [V]."""
        mich = get_michelle()
        ego = park.GetBall(park.ego)
        ok, v = safe(lambda: mich.CmdWarpToStuff('item', ball_id, minRange=min_range))
        if not ok:
            return False, 'CmdWarpToStuff raised %s' % text(v)
        went, _w = wait_for(lambda: getattr_safe(ego, 'mode') == MODE_WARP, timeout_ms=30000)
        if not went:
            return False, 'never entered DSTBALL_WARP (mode %s)' % text(getattr_safe(ego, 'mode'))
        landed, waited = wait_for(lambda: getattr_safe(ego, 'mode') != MODE_WARP,
                                  timeout_ms=timeout_ms, step_ms=500)
        return bool(landed), 'warp over after %s ms, %s m from the target' % (
            text(waited), fmt(dist_to(park, ball_id), 0))

    def approach(park, ball_id, within_m, timeout_ms=200000):
        """`CmdFollowBall(ball, range)` [A] then wait to be inside `within_m`."""
        rbp = get_michelle().GetRemotePark()
        ok, v = safe(lambda: rbp.CmdFollowBall(ball_id, max(50, int(within_m / 2))))
        if not ok:
            return False, 'CmdFollowBall raised %s' % text(v)
        # a ship leaves the station with its speed fraction at 0 and Follow
        # does not raise it: the throttle is the pilot's [V: run 2026-10-28,
        # 25112 m after 200 s with the follow accepted; throttle_and_warp
        # sends CmdSetSpeedFraction(1.0) the same way]
        safe(lambda: rbp.CmdSetSpeedFraction(1.0))
        trail = []

        def close_enough():
            d = dist_to(park, ball_id)
            if len(trail) < 400 and (not trail or len(trail) % 40 == 0):
                eb = park.GetBall(park.ego)
                sp = (getattr_safe(eb, 'vx', 0.0) ** 2 + getattr_safe(eb, 'vy', 0.0) ** 2
                      + getattr_safe(eb, 'vz', 0.0) ** 2) ** 0.5
                trail.append('%s m @ %s m/s' % (fmt(d, 0), fmt(sp, 0)))
            trail.append('.')
            return (d or 1e12) < within_m
        near, waited = wait_for(close_enough, timeout_ms=timeout_ms, step_ms=500)
        return bool(near), '%s m from the target after %s ms; trail %s' % (
            fmt(dist_to(park, ball_id), 0), text(waited),
            text([t for t in trail if t != '.'][:8]))

    def lock_target(ball_id, timeout_ms=30000):
        """`svc.target.TryLockTarget` [A] and wait for it in `GetTargets()`."""
        tgt = get_svc('target')
        if tgt is None:
            return False, 'no svc.target'
        ok, v = safe(lambda: tgt.TryLockTarget(ball_id))
        if not ok:
            return False, 'TryLockTarget raised %s' % text(v)
        got, waited = wait_for(lambda: ball_id in (tgt.GetTargets() or {}),
                               timeout_ms=timeout_ms)
        return bool(got), 'in svc.target.GetTargets() after %s ms: %s' % (
            text(waited), text(bool(got)))

    def go_to_rock(park, within_m=3000):
        """Warp to the nearest belt, find a rock, approach it.
        `(rock_ball_id or None, detail)`."""
        belts = slims_where(park, lambda s: getattr_safe(s, 'groupID')
                            == const_of('groupAsteroidBelt', GROUP_ASTEROID_BELT))
        if not belts:
            return None, 'no asteroid belt in the park'
        best = sorted([(dist_to(park, b) or 1e18, b) for b, _s in belts])[0][1]
        ok, detail = warp_to(park, best)
        if not ok:
            return None, 'warp to belt %s: %s' % (text(best), detail)
        rocks, waited = wait_for(
            lambda: slims_where(park, lambda s: getattr_safe(s, 'categoryID')
                                == const_of('categoryAsteroid', CATEGORY_ASTEROID)),
            timeout_ms=20000)
        if not rocks:
            return None, 'no asteroid appeared within %s ms of landing' % text(waited)
        rock = sorted([(dist_to(park, r) or 1e18, r) for r, _s in rocks])[0][1]
        ok, d2 = approach(park, rock, within_m)
        return (rock if ok else None), 'belt %s; rock %s of %d; %s' % (
            text(best), text(rock), len(rocks), d2)

    def module_active(item_id):
        """True/False if the client can tell whether a module's default effect
        is running, else None.  [A] `godmaItem.effects[name].isActive`."""
        eff = module_effect_name(item_id)
        g = get_svc('godma')
        ok, it = safe(lambda: g.GetItem(item_id))
        if ok and it is not None and eff:
            ok2, v = safe(lambda: bool(it.effects[eff].isActive))
            if ok2:
                return v
        return None

    def load_ammo(module_ids, charge_type_id, charge_item):
        """Load a hangar/cargo charge stack into modules.  [A]
        `dogmaLocation.LoadAmmoToModules(shipID, moduleIDs, chargeItemIDs,
        ammoLocationID)` [V: clientDogmaLocation.py:957, 4 args + self].
        `charge_type_id` is kept for the callers and unused.  `(ok, detail)`."""
        loc = dogma_loc()
        sess = builtin('session')
        if loc is None:
            return False, 'no dogma location'
        ok, v = safe(lambda: loc.LoadAmmoToModules(
            sess.shipid, list(module_ids), [charge_item.itemID],
            charge_item.locationID))
        return ok, 'LoadAmmoToModules: %s' % (text(v)[:160] if not ok else 'accepted')

    # -- an alliance to hold things with (used by the sov scenarios) --------

    def ensure_alliance():
        """`(corp_id, alliance_id, detail)`.  The character's alliance, founded
        if it has none: GM ISK and skill, `AddCorporation`, a Master Wallet
        deposit, `CreateAlliance` (the calls `fci_corp_alliance` asserts one by
        one).  [A] `AddCorporation`'s positional shape; the server reads it by
        argument name."""
        sess = builtin('session')
        aid = getattr_safe(sess, 'allianceid')
        if aid:
            return getattr_safe(sess, 'corpid'), aid, 'already in alliance %s' % text(aid)
        gm('/giveisk 3000000000')
        gm('/giveskill Corporation Management 1')
        sfx = uniq(4)
        old = getattr_safe(sess, 'corpid')
        ok, v = rcall('corpRegistry', 'AddCorporation', 'Fci Corp ' + sfx, 'F' + sfx,
                      'f-ci', '', 0.0, 1, 1, 1, 1, 1, 1, True, False, 0.0)
        if not ok:
            return None, None, 'AddCorporation: ' + text(v)
        got, _w = wait_for(lambda: getattr_safe(builtin('session'), 'corpid') != old,
                           timeout_ms=30000)
        corp = getattr_safe(builtin('session'), 'corpid')
        if not got:
            return None, None, 'session.corpid never changed from %s' % text(old)
        ok, v = rcall_kw('account', 'GiveCash', (corp, 1000000000.0, 'fee'),
                         {'toAccountKey': 1000})
        if not ok:
            return corp, None, 'Master Wallet deposit: ' + text(v)
        ok, v = rcall('corpRegistry', 'CreateAlliance', 'Fci Alliance ' + sfx, 'A' + sfx,
                      'f-ci', '')
        if not ok:
            return corp, None, 'CreateAlliance: ' + text(v)
        got, _w = wait_for(lambda: getattr_safe(builtin('session'), 'allianceid'),
                           timeout_ms=30000)
        return corp, got, ('founded alliance %s' % text(got)) if got else 'allianceid never arrived'

    # -- end of the fci block ------------------------------------------------

    # -- the Proving Grounds duel (as fci_proving_duel) ---------------------------------------------

    GROUP_CAPSULE = 29              # const.groupCapsule [V]
    ABYSS_MIN = 32000000            # idCheckers.mapAbyssalSystemMin [V]
    ABYSS_MAX = 32999999
    FLAG_CARGO = 5                  # flagCargo
    DURATION_S = 15 * 60            # DEFAULT_PVP_CONTENT_DURATION [V]
    GUN = '200mm autocannon i'
    AMMO = 'emp s'
    MIN_APART_M = 20000

    # The harness sets this to the OTHER client's character id
    # (`tools/client-ci.sh`: `^ *EXPECT_CHARID *= *0 *$`).
    EXPECT_CHARID = 0
    PEER_WAIT_MS = 300000           # a bound on the other client's boot, never a claim
    MATCH_WAIT_MS = 240000
    KILL_WAIT_MS = 900000
    HOME_WAIT_MS = 180000

    def in_abyss(system):
        return system is not None and ABYSS_MIN <= system <= ABYSS_MAX

    def my_system():
        return getattr_safe(builtin('session'), 'solarsystemid2')

    def jump_codes(error):
        """The codes of a `PVPJumpError` (`error.dict['errors']`), or None."""
        if getattr_safe(error, 'msg') != 'PVPJumpError':
            return None
        d = getattr_safe(error, 'dict')
        try:
            return [pair[0] for pair in d['errors']]
        except Exception:
            return None

    def join_call(method, item_id, type_id):
        """`(ok, answer, error)`: one call on `pvpFilamentMgr`."""
        sm_ = builtin('sm')
        try:
            return True, getattr(sm_.RemoteSvc('pvpFilamentMgr'), method)(item_id, type_id), None
        except Exception as e:
            return False, None, e

    def units_in(rows, type_id):
        n = 0
        for r in (rows or []):
            if getattr_safe(r, 'typeID') == type_id:
                n += int(getattr_safe(r, 'stacksize', getattr_safe(r, 'quantity', 1)) or 1)
        return n

    def first_row(rows, type_id):
        for r in (rows or []):
            if getattr_safe(r, 'typeID') == type_id:
                return r
        return None

    # -- the event, the hull ---------------------------------------------------

    def duel_event():
        """The active 2x1 event with a filament and a ship list, or None."""
        ok, events = safe(lambda: svc_events())
        if not ok:
            return None
        for ev in (events or []):
            if (getattr_safe(ev, 'numberOfFleets') == 2 and getattr_safe(ev, 'fleetSize') == 1
                    and getattr_safe(ev, 'filamentTypeID')
                    and getattr_safe(ev, 'shipRestrictions') is not None):
                return ev
        return None

    def svc_events():
        return get_svc('pvpFilamentSvc').GetActiveEvents()

    def hull_candidates(list_id):
        def run():
            import evetypes
            return sorted(evetypes.GetTypeIDsByListID(list_id))
        ok, v = safe(run)
        return list(v) if ok and v else []

    def pick_hull(list_id):
        """GM-make a hull from the list until one boards.  `(type_id, detail)`."""
        tried = []
        for t in hull_candidates(list_id)[:8]:
            gm('/createitem %s' % text(t))
            item, why = find_hangar_item(t, timeout_ms=8000)
            if item is None:
                tried.append('%s: not in the hangar' % text(t))
                continue
            grant_skills_for(t)
            ok, detail = board_ship(t)
            if ok:
                return t, detail
            tried.append('%s: %s' % (text(t), text(detail)[:80]))
        return None, '; '.join(tried)

    def stow_filament(type_id):
        """A hangar stack of the filament into the active ship's cargo.
        `(item_id or None, detail)`."""
        item, why = find_hangar_item(type_id)
        if item is None:
            return None, why
        sess = builtin('session')
        ok, v = safe(lambda: get_svc('invCache').GetInventoryFromId(sess.shipid).Add(
            item.itemID, item.locationID, qty=getattr_safe(item, 'stacksize') or 1,
            flag=FLAG_CARGO))
        if not ok:
            return None, 'cargo Add raised %s' % text(v)[:200]
        found = [None]

        def in_cargo():
            ok_, rows = ship_items()
            found[0] = first_row(rows, type_id) if ok_ else None
            return found[0]
        wait_for(in_cargo, timeout_ms=15000, step_ms=500)
        row = found[0]
        if row is None:
            return None, 'the filament never showed in the ship cargo'
        return getattr_safe(row, 'itemID'), 'cargo row %s' % text(getattr_safe(row, 'itemID'))

    def arm_gun():
        """A's gun and ammo: fit, online, load.  `(module ids, ok)`."""
        gun = type_ids_named(GUN, exact=True)
        ammo = type_ids_named(AMMO, exact=True)
        precondition('the client knows the gun and the ammo', bool(gun and ammo),
                     'gun=%s ammo=%s' % (text(gun), text(ammo)))
        if not (gun and ammo):
            return [], False
        for line in ('/giveskill Gunnery 3', '/giveskill Small Projectile Turret 3',
                     '/createitem "200mm AutoCannon I" 2', '/createitem "EMP S" 500'):
            gm_check('GM: ' + line, line)
        mods = []
        for slot in (FLAG_HI0, FLAG_HI0 + 1):
            ok, detail = fit_module(gun[0], slot)
            check('a gun fits at flag %d' % slot, ok, detail)
            m = module_item(gun[0], slot)
            if m is not None:
                mods.append(m)
        if not mods:
            return [], False
        for m in mods:
            ok, detail = online_module(m.itemID)
            check('module %s onlines' % text(m.itemID), ok, detail)
        charge, why = find_hangar_item(ammo[0])
        check('the EMP S stack is in the hangar', charge is not None, why)
        if charge is None:
            return mods, False
        ok, detail = load_ammo([m.itemID for m in mods], ammo[0], charge)
        check('the guns take the EMP S', ok, detail)
        return mods, bool(ok)

    # -- the client's own state --------------------------------------------------

    def pvp_timer_value():
        """`(value, detail)` of the infoPanel's `AbyssalPvpExpiration` timer."""
        def run():
            from eve.client.script.ui.crimewatch import crimewatchTimers as cwt
            name = cwt.CRIMEWATCH_TIMER_DATA[cwt.TimerType.AbyssalPvpExpiration].timerAttributeName
            box = builtin('sm').GetService('infoPanel').combatTimerContainer
            return getattr(box, name, None) if box is not None else None
        ok, v = safe(run)
        return (v, '') if ok else (None, text(v)[:160])

    def timer_end(v):
        """The end filetime in a timer value [A]: a number, a pair, or an object."""
        if v is None:
            return None
        if isinstance(v, (int, long, float)):
            return v
        try:
            nums = [x for x in v if isinstance(x, (int, long, float))]
            if nums:
                return max(nums)
        except Exception:
            pass
        for name in ('endTime', 'end_time', 'expiry', 'expiryTime', 'timestamp'):
            n = getattr_safe(v, name)
            if isinstance(n, (int, long, float)):
                return n
        return None

    def seconds_left():
        """`(seconds or None, shape)` until the timer ends."""
        v, why = pvp_timer_value()
        end = timer_end(v)
        if end is None:
            return None, '%s %s' % (shape(v), why)
        import blue
        return (end - blue.os.GetWallclockTime()) / 10000000.0, shape(v)

    def hull_of(park, charid):
        """`(ballID, slim)` of the pilot's ship that is not a capsule, or None."""
        cap = const_of('groupCapsule', GROUP_CAPSULE)
        for b, s in slims_where(park, lambda s: getattr_safe(s, 'charID') == charid):
            if getattr_safe(s, 'groupID') != cap:
                return b, s
        return None

    def balls_of_type(park, const_name, default):
        t = const_of(const_name, default)
        return slims_where(park, lambda s: getattr_safe(s, 'typeID') == t)

    def null_candidates(home):
        cands = map_systems(
            lambda row: float(row.securityStatus) < 0.05 and not getattr_safe(row, 'factionID'),
            limit=20)
        return [c for c in cands if c != home]

    def go_to(system):
        for attempt in (1, 2):
            gm('/tr me %d' % system)
            got, _w = wait_for(lambda: my_system() == system, timeout_ms=45000, step_ms=500)
            if got:
                def parked():
                    p = get_michelle().GetBallpark()
                    return bool(p is not None and getattr_safe(p, 'solarsystemID') == system
                                and getattr_safe(p, 'ego') and p.GetBall(p.ego))
                wait_for(parked, timeout_ms=90000, step_ms=500)
                import blue
                wait_for(lambda: (getattr_safe(builtin('session'), 'nextSessionChange') or 0)
                         <= blue.os.GetSimTime(), timeout_ms=30000, step_ms=500)
                sleep_ms(1000)
                return True
            sleep_ms(10000)
        return False

    def stop_and_wait_vulnerable():
        """The undock gives 30 s of invulnerability and a join in it is refused with 17:
        stop (any movement order breaks it [I]) and wait until no timer is shown."""
        stopped, stop_v = safe(lambda: get_michelle().GetRemotePark().CmdStop())
        if not check('a stop order was sent to break the undock invulnerability',
                     stopped, 'CmdStop raised %s' % text(stop_v)):
            return False

        def invuln_timer():
            from eve.client.script.ui.crimewatch import crimewatchTimers as cwt
            name = cwt.CRIMEWATCH_TIMER_DATA[cwt.TimerType.Invulnerable].timerAttributeName
            box = builtin('sm').GetService('infoPanel').combatTimerContainer
            return getattr(box, name, None) if box is not None else None

        def none_shown():
            ok_t, v = safe(invuln_timer)
            return ok_t and v is None
        clear, waited = wait_for(none_shown, timeout_ms=35000, step_ms=500)
        return bool(check('the client shows no Invulnerable timer', bool(clear),
                          'still shown after %s ms' % text(waited)))

    def end_gate_like_the_menu(gate_id):
        """`RealActivatePVPAbyssalEndGate` (`movementFunctions.py:624`); retried only
        while the client's own session-change timer refuses."""
        sm_ = builtin('sm')
        ok, err = False, None
        for _i in range(20):
            try:
                sm_.GetService('sessionMgr').PerformSessionChange(
                    'abyssToKnownJump', sm_.RemoteSvc('pvpFilamentMgr').AbyssalPVPEndGateActivation,
                    gate_id)
                return True, None
            except Exception as e:
                ok, err = False, e
                if getattr_safe(e, 'msg') != 'PerformSessionChangeInProgress':
                    break
                sleep_ms(3000)
        return ok, err

    # -- the results (#66) ---------------------------------------------------------

    STAT_WAIT_MS = 20000            # a push after the match, with no new call
    REWARD_WAIT_MS = 20000
    KREDITS_DEFAULT = 52996         # const.typeKredits [V] (inventorycommon/const.py:1657)
    # The skill point token types of the rewards [V] (get_redeem_data keys): the server skips
    # them without a points table, so they are never claimed.
    SP_TYPES = (43680, 52269, 54650)

    def event_key(ev):
        """`GetEventID(info)`: '<matchTypeID>_<scheduleID>' [V] (util.py:146)."""
        return '%s_%s' % (text(getattr_safe(ev, 'matchTypeID')), text(getattr_safe(ev, 'scheduleID')))

    def event_data(ev):
        """The service's own per-event cache entry, or None."""
        ok, data = safe(lambda: get_svc('pvpFilamentSvc').GetAllEventDataByEventID()[event_key(ev)])
        return data if ok else None

    def held_statistics(ev):
        d = event_data(ev)
        return getattr_safe(d, 'statistics') if d is not None else None

    def stat_val(stats, key):
        try:
            return int(stats[key])
        except Exception:
            return None

    def ask_statistics(ev):
        """The client's own `GetCharacterStatistics(info)`; it asks the server only
        while it holds nothing, and the answer is the push [V] (svc:73-80).
        `(statistics or None, ms waited)`."""
        safe(lambda: get_svc('pvpFilamentSvc').GetCharacterStatistics(ev))
        got, waited = wait_for(lambda: held_statistics(ev), timeout_ms=30000, step_ms=500)
        s = held_statistics(ev)
        return (dict(s) if got and s else None), waited

    def settle_results(label, ev, base, d_wins, d_losses):
        """Within 20 s and with no new call, the held statistics show the match."""
        want_w = (stat_val(base, 'wins') or 0) + d_wins
        want_l = (stat_val(base, 'losses') or 0) + d_losses

        def landed():
            s = held_statistics(ev)
            return (stat_val(s, 'wins') == want_w and stat_val(s, 'losses') == want_l
                    and (stat_val(s, 'rank') or 0) >= 1)
        got, waited = wait_for(landed, timeout_ms=STAT_WAIT_MS, step_ms=500)
        s = held_statistics(ev)
        check('%s: the statistics were pushed unasked (wins %d, losses %d, rank >= 1)'
              % (label, want_w, want_l), bool(got),
              'held %s after %s ms; baseline %s' % (text(s), text(waited), text(base)))
        return bool(got)

    def entry_field(entry, name):
        try:
            return entry[name]
        except Exception:
            return getattr_safe(entry, name)

    def board_index(ev, charid):
        board = getattr_safe(event_data(ev), 'leaderboard')
        try:
            for i, e in enumerate(board):
                if entry_field(e, 'character_id') == charid:
                    return i
        except Exception:
            pass
        return None

    def reward_rows(ev):
        """`[(typeID, amount)]` of the event's reward list."""
        out = []
        for r in (getattr_safe(ev, 'rewards') or []):
            t = getattr_safe(r, 'typeID')
            if t is not None:
                out.append((t, getattr_safe(r, 'amount')))
        return out

    def redeem_tokens():
        ok, v = rcall('userSvc', 'GetRedeemTokens')
        return list(v) if ok and v else []

    def wealth():
        ok, v = safe(lambda: builtin('sm').GetService('wallet').GetWealth())
        return v if ok and isinstance(v, (int, long, float)) else None

    def hint_text(message_id):
        def run():
            import localization
            return localization.GetByMessageID(message_id)
        ok, v = safe(run)
        return text(v)[:300]

    def dock_home(station):
        """`/tr me <station>` [A] (the route fci_fw_enlist.py uses), then wait for the dock."""
        gm('/tr me %d' % station)
        got, waited = wait_for(lambda: getattr_safe(builtin('session'), 'stationid') == station,
                               timeout_ms=60000, step_ms=500)
        return bool(got), 'stationid %s after %s ms' % (
            text(getattr_safe(builtin('session'), 'stationid')), text(waited))

    # -- the roles ----------------------------------------------------------------

    def role_a(park, me, mods, ship_at_start, ev, base, spy, home_station):
        B = EXPECT_CHARID
        sched = getattr_safe(ev, 'scheduleID')
        peer = hull_of(park, B)
        ball_b = peer[0]
        ok, detail = approach(park, ball_b, 1500)
        check('A closes on B\'s ship (to < 1.5 km)', ok, detail)
        if not ok:
            return
        ok, detail = lock_target(ball_b)
        check('A locks B\'s ship', ok, detail)
        if not ok:
            return
        for m in mods:
            ok, detail = activate_module(m.itemID)
            check('gun %s activates on B' % text(m.itemID), ok, detail)
        state = {'polls': 0}

        def fight_over():
            state['polls'] += 1
            if state['polls'] % 15 == 0:
                for m in mods:
                    if module_active(m.itemID) is False:
                        activate_module(m.itemID)
            return hull_of(park, B) is None
        gone, waited = wait_for(fight_over, timeout_ms=KILL_WAIT_MS, step_ms=1000)
        check('B\'s hull leaves A\'s park', bool(gone),
              '%s ms after the first volley (%d poll(s))' % (text(waited), state['polls']))
        for m in mods:
            deactivate_module(m.itemID)
        if not gone:
            return
        # the results, pushed with no new call (#66)
        settle_results('A', ev, base, 1, 0)
        above, waited = wait_for(
            lambda: board_index(ev, me) is not None and board_index(ev, B) is not None
            and board_index(ev, me) < board_index(ev, B), timeout_ms=STAT_WAIT_MS, step_ms=500)
        check('A\'s leaderboard shows A above B', bool(above),
              'A at %s, B at %s after %s ms' % (text(board_index(ev, me)),
                                                 text(board_index(ev, B)), text(waited)))
        # the decision: the conduit and the ring
        gate, waited = wait_for(lambda: balls_of_type(park, 'typeAbyssPvPGate', 49563),
                                timeout_ms=60000, step_ms=1000)
        check('the conduit (typeAbyssPvPGate) appears on A\'s grid', bool(gate),
              '%s ball(s) after %s ms' % (text(len(gate or [])), text(waited)))
        rings = balls_of_type(park, 'typeAbyssPVPArenaStructure', 55768)
        done = [getattr_safe(s, 'eventComplete') for _b, s in rings]
        check('the ring\'s slim says eventComplete == 1', 1 in done,
              '%s ring(s), eventComplete %s' % (text(len(rings)), text(done)))
        if not gate:
            return
        # the conduit, as the menu runs it
        gate_id = gate[0][0]
        ok, err = end_gate_like_the_menu(gate_id)
        check('RealActivatePVPAbyssalEndGate is accepted', ok, text(err)[:200])
        if not ok:
            return
        home, waited = wait_for(lambda: my_system() is not None and not in_abyss(my_system()),
                                timeout_ms=HOME_WAIT_MS, step_ms=1000)
        check('A lands in a system that is not abyssal', bool(home),
              'in %s after %s ms' % (text(my_system()), text(waited)))
        left, waited = wait_for(lambda: pvp_timer_value()[0] is None, timeout_ms=60000,
                                step_ms=1000)
        check('the PvP timer 14 is gone after the conduit', bool(left),
              'shape %s' % shape(pvp_timer_value()[0]))
        if not home:
            return
        award_and_claim(ev, sched, spy, home_station)

    def award_and_claim(ev, sched, spy, home_station):
        """The QA event never ends, so the GM pays it: `/pg award <scheduleID>`."""
        rewards = reward_rows(ev)
        kredits = const_of('typeKredits', KREDITS_DEFAULT)
        item_types = sorted(set([t for t, _a in rewards
                                 if t != kredits and t not in SP_TYPES]))
        has_isk = kredits in [t for t, _a in rewards]
        wealth_before = wealth()
        before_queue = spy['OnRedeemingQueueUpdated']
        before_account = len(spy['accounts'])
        ok, reply = gm_check('A runs /pg award for the event', '/pg award %s' % text(sched),
                             expect=['awarded 1 pilot'])
        if not ok:
            return
        if item_types:
            told, waited = wait_for(lambda: spy['OnRedeemingQueueUpdated'] > before_queue,
                                    timeout_ms=REWARD_WAIT_MS, step_ms=500)
            check('A sees OnRedeemingQueueUpdated', bool(told),
                  '%s event(s) after %s ms' % (text(spy['OnRedeemingQueueUpdated'] - before_queue),
                                               text(waited)))
            have = set([getattr_safe(t, 'typeID') for t in redeem_tokens()])
            missing = [t for t in item_types if t not in have]
            check('userSvc.GetRedeemTokens holds every item reward type', not missing,
                  'missing %s of %s; holds %s' % (text(missing), text(item_types), text(sorted(have))))
        if has_isk:
            got, waited = wait_for(lambda: len(spy['accounts']) > before_account,
                                   timeout_ms=REWARD_WAIT_MS, step_ms=500)
            last = spy['accounts'][-1] if spy['accounts'] else None
            balance = last[-1] if last else None
            rose = (isinstance(balance, (int, long, float)) and
                    (wealth_before is None or balance > wealth_before))
            check('OnAccountChange reports a higher wallet after the Kredits reward', bool(got) and rose,
                  'before %s, event %s after %s ms' % (text(wealth_before), text(last), text(waited)))
        # the claim needs a station
        docked, detail = dock_home(home_station)
        check('A docks to claim the items', docked, detail)
        if not docked or not item_types:
            return
        tokens = [t for t in redeem_tokens() if getattr_safe(t, 'typeID') in item_types]
        check('a redeem token of an item reward is waiting', bool(tokens), text(len(tokens)))
        if not tokens:
            return
        tok = tokens[0]
        type_id = getattr_safe(tok, 'typeID')
        qty = int(getattr_safe(tok, 'quantity') or 1)
        rows_before = hangar_items()[1] if hangar_items()[0] else []
        held_before = units_in(rows_before, type_id)
        ok, ans = rcall('userSvc', 'ClaimRedeemTokens',
                        [(getattr_safe(tok, 'tokenID'), getattr_safe(tok, 'massTokenID'))],
                        getattr_safe(builtin('session'), 'charid'), False)
        check('ClaimRedeemTokens is accepted', ok, text(ans)[:200])
        if not ok:
            return

        def rose():
            ok_h, rows = hangar_items()
            return ok_h and units_in(rows, type_id) >= held_before + qty
        got, waited = wait_for(rose, timeout_ms=REWARD_WAIT_MS, step_ms=500)
        ok_h, rows = hangar_items()
        check('the claimed reward is in the hangar (count rose by the amount)', bool(got),
              'type %s: %s before, %s after, amount %s, after %s ms' % (
                  text(type_id), text(held_before),
                  text(units_in(rows, type_id) if ok_h else None), text(qty), text(waited)))
        gm_check('a second /pg award grants nothing', '/pg award %s' % text(sched),
                 expect=['awarded 0 pilot'])

    def role_b(park, me, ship_at_start, ev, base):
        A = EXPECT_CHARID
        a_hull = hull_of(park, A)
        # An undocked ship cannot be hurt until it moves, locks or fires (invuln.rs);
        # B locks quietly so A's volleys land.
        if a_hull is not None:
            safe(lambda: lock_target(a_hull[0]))
        safe(lambda: get_michelle().GetRemotePark().CmdSetSpeedFraction(0.0))

        def died():
            now = getattr_safe(builtin('session'), 'shipid')
            return bool(now) and now != ship_at_start
        gone, waited = wait_for(died, timeout_ms=KILL_WAIT_MS, step_ms=1000)
        check('B\'s ship is destroyed (session.shipid changes)', bool(gone),
              'after %s ms of waiting' % text(waited))
        if not gone:
            return
        settle_results('B', ev, base, 0, 1)
        home, waited = wait_for(lambda: my_system() is not None and not in_abyss(my_system()),
                                timeout_ms=HOME_WAIT_MS, step_ms=1000)
        check('B\'s capsule lands in a system that is not abyssal (home, 3 s after)', bool(home),
              'in %s after %s ms' % (text(my_system()), text(waited)))
        left, waited = wait_for(lambda: pvp_timer_value()[0] is None, timeout_ms=60000,
                                step_ms=1000)
        check('the PvP timer 14 is gone for B at home', bool(left),
              'shape %s' % shape(pvp_timer_value()[0]))
        gm_check('B has no win and has not been paid', '/pg stats',
                 expect=['0 win', 'not paid'])

    def run():
        sess = builtin('session')
        me = getattr_safe(sess, 'charid')
        precondition('the harness named the other pilot (run with --with-second)',
                     bool(EXPECT_CHARID), 'EXPECT_CHARID %s' % text(EXPECT_CHARID))
        if not EXPECT_CHARID:
            return
        is_a = me < EXPECT_CHARID
        say('Proving Grounds results role: %s (me %s, other %s)' % (
            'A' if is_a else 'B', text(me), text(EXPECT_CHARID)))
        check('this client took a role', True, 'role %s' % ('A, the winner' if is_a else 'B, the loser'))
        svc = get_svc('pvpFilamentSvc')
        precondition('the client runs pvpFilamentSvc', svc is not None, 'no pvpFilamentSvc')
        home_station = getattr_safe(sess, 'stationid')
        precondition('docked at the start', bool(home_station),
                     'session.stationid = %s' % text(home_station))
        ev = duel_event()
        precondition('an active 2x1 event with a filament and a ship list (the QA row)',
                     ev is not None, shape(svc_events() if svc is not None else None))
        if ev is None:
            return
        rewards = reward_rows(ev)
        precondition('the event carries a reward list', bool(rewards), shape(getattr_safe(ev, 'rewards')))
        # the baseline, before any match: the client's own ask, answered by the push
        base, waited = ask_statistics(ev)
        check('GetCharacterStatistics is answered by the statistics push', base is not None,
              'after %s ms: %s' % (text(waited), text(base)))
        if base is None:
            return
        precondition('a fresh world: no wins, no rank before the match (rewards pay once per pilot)',
                     stat_val(base, 'rank') == 0 and stat_val(base, 'wins') == 0, text(base))
        say('rewards hint: %s' % hint_text(getattr_safe(ev, 'rewardsHintID')))
        say('rules hint: %s' % hint_text(getattr_safe(ev, 'rulesHintID')))
        fil = getattr_safe(ev, 'filamentTypeID')
        hull, detail = pick_hull(getattr_safe(ev, 'shipRestrictions'))
        precondition('a hull of the match type\'s ship list boards', hull is not None, detail)
        if hull is None:
            return
        mods = []
        if is_a:
            mods, ok = arm_gun()
            if not ok:
                return
        gm_check('two filaments', '/createitem %s 2' % text(fil))
        item_id, detail = stow_filament(fil)
        check('the filaments are in the ship cargo', item_id is not None, detail)
        if item_id is None:
            return
        home = my_system()
        ship_at_start = getattr_safe(builtin('session'), 'shipid')
        ok, detail = undock()
        check('undocked into space', ok, detail)
        if not ok:
            return
        cands = null_candidates(home)
        precondition('the client knows a null-sec system to go to', bool(cands),
                     'candidates %s' % text(cands))
        if not cands:
            return
        reached = go_to(cands[0])
        check('/tr me lands in the chosen system', reached,
              'wanted %s, in %s' % (text(cands[0]), text(my_system())))
        if not reached:
            return
        park, ball = get_ego_ball()
        check('the ego ball is in the park', park is not None and ball is not None, 'no park/ball')
        if park is None or ball is None:
            return
        if not stop_and_wait_vulnerable():
            return
        # the notify listener, before the join: the match, the redeem queue, the wallet
        spy = {'OnMatchFound': 0, 'OnProvingGroundsMatchFound': 0,
               'OnRedeemingQueueUpdated': 0, 'accounts': []}

        class Spy(object):
            __notifyevents__ = ['OnMatchFound', 'OnProvingGroundsMatchFound',
                                'OnRedeemingQueueUpdated', 'OnAccountChange']

            def OnMatchFound(self, *args):
                spy['OnMatchFound'] += 1

            def OnProvingGroundsMatchFound(self, *args):
                spy['OnProvingGroundsMatchFound'] += 1

            def OnRedeemingQueueUpdated(self, *args):
                spy['OnRedeemingQueueUpdated'] += 1

            def OnAccountChange(self, *args):
                spy['accounts'].append(args)
        spy_obj = Spy()
        ok, v = safe(lambda: builtin('sm').RegisterNotify(spy_obj))
        check('a notify listener is registered for the match, the redeem queue and the wallet',
              ok, text(v)[:160])
        ok, ans, err = join_call('JoinPVPQueue', item_id, fil)
        codes = jump_codes(err)
        check('JoinPVPQueue answers an estimate below 1', ok and isinstance(ans, (int, long, float)) and ans < 1,
              'ok %s, answer %s, codes %s, error %s' % (text(ok), text(ans), text(codes), text(err)[:200]))
        if not ok:
            return
        landed, waited = wait_for(lambda: in_abyss(my_system()), timeout_ms=MATCH_WAIT_MS, step_ms=1000)
        check('the match forms and the pilot lands in an abyssal system', bool(landed),
              'in %s after %s ms' % (text(my_system()), text(waited)))
        if not landed:
            return
        # The session names the arena before the old system's park is gone.
        def arena_park():
            p = get_michelle().GetBallpark()
            return p is not None and getattr_safe(p, 'solarsystemID') == my_system()
        wait_for(arena_park, timeout_ms=60000, step_ms=250)
        park, ball = get_ego_ball()
        check('the ego ball is in the arena park', park is not None and ball is not None, 'no park/ball')
        if park is None or ball is None:
            return
        peer, waited = wait_for(lambda: hull_of(park, EXPECT_CHARID), timeout_ms=PEER_WAIT_MS, step_ms=1000)
        check('the other pilot\'s ship is on the same grid', bool(peer), 'after %s ms' % text(waited))
        if not peer:
            return
        if is_a:
            role_a(park, me, mods, ship_at_start, ev, base, spy, home_station)
        else:
            role_b(park, me, ship_at_start, ev, base)

    def eoci_body():
        mark = log_mark()
        run()
        # [A] the death scene is not shipped in the offline client's resources.
        no_new_tracebacks('Proving Grounds results', mark, ignore=('Unable to load podDeathScene',))

    # -- end of the scenario body ------------------------------------------
    # PRELUDE (part 2) -- identical in every scenario.  Always writes the
    # verdict, even on catastrophe: a missing file and a failing check are
    # different diagnoses and the harness tells them apart.

    error = None
    try:
        eoci_body()
    except Exception:
        error = traceback.format_exc()
    finally:
        if not checks and error is None:
            check('scenario recorded at least one check', False,
                  'the body returned without asserting anything')
        try:
            write_result(error)
        except Exception:
            say('write_result itself raised:\n%s' % traceback.format_exc())
        quit_client('eve-offline client-ci: %s finished' % EOCI_NAME)


eoci_main(EOCI_SCENARIO)
