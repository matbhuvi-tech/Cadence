"""Fail-closed event-loop primitive for future co-located playback coordination.

This primitive is not connected to a playback-state source yet. Co-located mode
must remain disabled until authenticated state delivery and work cancellation
are wired end-to-end.
"""
import asyncio
from dataclasses import dataclass


@dataclass(frozen=True)
class PlaybackPermit:
    _revoked: asyncio.Event

    @property
    def valid(self):
        return not self._revoked.is_set()

    async def cancelled(self):
        await self._revoked.wait()

    async def run(self, operation):
        """Cancel an async operation if playback revokes this permit.

        The operation must cooperate with asyncio cancellation. Native CPU/GPU
        jobs require their own process cancellation and cannot use this alone.
        """
        if not self.valid:
            operation.close()
            raise RuntimeError("Playback is not confirmed idle")
        task = asyncio.create_task(operation)
        revoked = asyncio.create_task(self.cancelled())
        try:
            done, _ = await asyncio.wait((task, revoked), return_when=asyncio.FIRST_COMPLETED)
            if revoked in done or not self.valid:
                task.cancel()
                await asyncio.gather(task, return_exceptions=True)
                raise RuntimeError("Playback interrupted recommendation work")
            return await task
        finally:
            revoked.cancel()
            if not task.done():
                task.cancel()
            await asyncio.gather(task, revoked, return_exceptions=True)


class PlaybackGate:
    """Only an authenticated, unexpired idle lease may admit new work."""

    def __init__(self):
        self._idle = False
        self._revoked = asyncio.Event()
        self._revoked.set()
        self._expiry = None

    def revoke(self):
        self._idle = False
        self._revoked.set()
        if self._expiry is not None:
            self._expiry.cancel()
            self._expiry = None

    def confirm_idle(self, lease_seconds):
        if not 0 < lease_seconds <= 30:
            self.revoke()
            raise ValueError("Idle lease must be between zero and 30 seconds")
        loop = asyncio.get_running_loop()
        if self._expiry is not None:
            self._expiry.cancel()
        if not self._idle:
            self._revoked = asyncio.Event()
        self._idle = True
        self._expiry = loop.call_later(lease_seconds, self.revoke)

    def acquire(self):
        if not self._idle:
            return None
        return PlaybackPermit(self._revoked)
