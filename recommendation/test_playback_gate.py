import asyncio
import unittest

from playback_gate import PlaybackGate


class PlaybackGateTests(unittest.IsolatedAsyncioTestCase):
    async def test_unknown_state_fails_closed_and_playback_revokes_permits(self):
        gate = PlaybackGate()
        self.assertIsNone(gate.acquire())
        gate.confirm_idle(1)
        permit = gate.acquire()
        self.assertTrue(permit.valid)
        gate.revoke()
        await asyncio.wait_for(permit.cancelled(), 1)
        self.assertFalse(permit.valid)
        self.assertIsNone(gate.acquire())
        gate.confirm_idle(1)
        self.assertTrue(gate.acquire().valid)
        self.assertFalse(permit.valid)
        gate.revoke()

    async def test_expired_or_invalid_lease_fails_closed(self):
        gate = PlaybackGate()
        gate.confirm_idle(0.01)
        permit = gate.acquire()
        await asyncio.wait_for(permit.cancelled(), 1)
        self.assertIsNone(gate.acquire())
        with self.assertRaises(ValueError):
            gate.confirm_idle(31)
        self.assertIsNone(gate.acquire())

    async def test_renewal_keeps_existing_permit_valid(self):
        gate = PlaybackGate()
        gate.confirm_idle(0.05)
        permit = gate.acquire()
        gate.confirm_idle(1)
        await asyncio.sleep(0.06)
        self.assertTrue(permit.valid)
        gate.revoke()

    async def test_revocation_cancels_inflight_async_work(self):
        gate = PlaybackGate()
        gate.confirm_idle(1)
        started = asyncio.Event()
        stopped = asyncio.Event()
        async def work():
            try:
                started.set()
                await asyncio.Event().wait()
            finally:
                stopped.set()
        task = asyncio.create_task(gate.acquire().run(work()))
        await started.wait()
        gate.revoke()
        with self.assertRaisesRegex(RuntimeError, "interrupted"):
            await task
        self.assertTrue(stopped.is_set())

    async def test_revoked_permit_never_starts_work(self):
        gate = PlaybackGate()
        gate.confirm_idle(1)
        permit = gate.acquire()
        gate.revoke()
        async def work():
            self.fail("work must not start")
        with self.assertRaisesRegex(RuntimeError, "not confirmed idle"):
            await permit.run(work())
