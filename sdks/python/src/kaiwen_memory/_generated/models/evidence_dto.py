from __future__ import annotations

from collections.abc import Mapping
from typing import Any, TypeVar, cast

from attrs import define as _attrs_define
from typing_extensions import Self

from ..types import UNSET, Unset

T = TypeVar("T", bound="EvidenceDto")


@_attrs_define
class EvidenceDto:
    """
    Attributes:
        kind (str): Free text, NOT validated and kept as given in the memory body. The registry record made
            from it uses `user_decision`, `agent_assertion`, `tool_result`, `test_result`,
            `file_content`, `git_commit` or `external_source`, or the M1 aliases `transcript`/`other`
            (agent_assertion), `file_hash` (file_content), `test_artifact` (test_result), `url`
            (external_source); any other value is registered as `agent_assertion`. Use `POST
            .../memories/{id}/evidence` for a validated kind.
        reference (str):
        note (None | str | Unset):
    """

    kind: str
    reference: str
    note: None | str | Unset = UNSET

    def to_dict(self) -> dict[str, Any]:
        kind = self.kind

        reference = self.reference

        note: None | str | Unset
        if isinstance(self.note, Unset):
            note = UNSET
        else:
            note = self.note

        field_dict: dict[str, Any] = {}

        field_dict.update(
            {
                "kind": kind,
                "reference": reference,
            }
        )
        if note is not UNSET:
            field_dict["note"] = note

        return field_dict

    @classmethod
    def from_dict(cls, src_dict: Mapping[str, Any]) -> Self:
        d = dict(src_dict)
        kind = d.pop("kind")

        reference = d.pop("reference")

        def _parse_note(data: object) -> None | str | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            return cast(None | str | Unset, data)

        note = _parse_note(d.pop("note", UNSET))

        evidence_dto = cls(
            kind=kind,
            reference=reference,
            note=note,
        )

        return evidence_dto
