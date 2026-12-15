"""Helpers shared by the sync and async resource modules."""

from __future__ import annotations

from typing import Any

from ._core import Call, info_for
from ._generated.models import PurgeDto, RedactRequest
from ._generated.types import UNSET
from dataclasses import dataclass, field

def _u(value: Any) -> Any:
    """None means 'not given' (the generated layer's UNSET)."""
    return UNSET if value is None else value


def _check_path_param(value: Any) -> None:
    if not isinstance(value, str) or value in ("", ".", ".."):
        raise ValueError(f"invalid identifier {value!r}: path parameters must be non-empty strings other than '.' and '..'")


def _call(op: str, module: Any, parse: Any, *args: Any, idempotency_key: str | None = None, **kw: Any) -> Call:
    for a in args:  # positional arguments of the generated builders are exactly the path parameters
        _check_path_param(a)
    return Call(info_for(op), module._get_kwargs(*args, **kw), parse.from_dict, idempotency_key)


@dataclass(frozen=True)
class ErasurePlan:
    """The preview of a redaction or session purge. Nothing is erased until it is confirmed.

    Obtain one from ``redactions.plan`` / ``sessions.plan_purge`` and pass it unchanged to
    ``redactions.confirm`` / ``sessions.confirm_purge``. ``preview`` lists what would be erased.
    The confirmation token is bound by the daemon to this exact selection and its state.
    """

    kind: str  # "redaction" | "session_purge"
    workspace_id: str
    selection: dict[str, Any]
    preview: PurgeDto = field(repr=False)
    token: str = field(repr=False)


class _Resource:
    def __init__(self, transport: Any) -> None:
        self._t = transport



def _expected(value: Any) -> int:
    if isinstance(value, bool) or not isinstance(value, int) or value < 1:
        raise ValueError("expected_revision must be a positive integer (the revision you last read)")
    return value


def _redact_body(sel: dict[str, Any], *, dry_run: bool, confirm: str | None) -> RedactRequest:
    return RedactRequest(
        memory_ids=sel["memory_ids"],
        session_id=_u(sel["session_id"]),
        conversations=sel["conversations"],
        event_ids=sel["event_ids"],
        checkpoint_ids=sel["checkpoint_ids"],
        tags=sel["tags"],
        dry_run=dry_run,
        confirm=_u(confirm),
    )
