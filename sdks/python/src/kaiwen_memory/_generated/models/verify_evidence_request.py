from __future__ import annotations

from collections.abc import Mapping
from typing import Any, TypeVar, cast

from attrs import define as _attrs_define
from typing_extensions import Self

from ..types import UNSET, Unset

T = TypeVar("T", bound="VerifyEvidenceRequest")


@_attrs_define
class VerifyEvidenceRequest:
    """
    Attributes:
        state (str): `verified` (or `user_approved` for user_decision evidence) or `rejected`.
        note (None | str | Unset):
    """

    state: str
    note: None | str | Unset = UNSET

    def to_dict(self) -> dict[str, Any]:
        state = self.state

        note: None | str | Unset
        if isinstance(self.note, Unset):
            note = UNSET
        else:
            note = self.note

        field_dict: dict[str, Any] = {}

        field_dict.update(
            {
                "state": state,
            }
        )
        if note is not UNSET:
            field_dict["note"] = note

        return field_dict

    @classmethod
    def from_dict(cls, src_dict: Mapping[str, Any]) -> Self:
        d = dict(src_dict)
        state = d.pop("state")

        def _parse_note(data: object) -> None | str | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            return cast(None | str | Unset, data)

        note = _parse_note(d.pop("note", UNSET))

        verify_evidence_request = cls(
            state=state,
            note=note,
        )

        return verify_evidence_request
