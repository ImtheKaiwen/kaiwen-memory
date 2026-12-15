from __future__ import annotations

from collections.abc import Mapping
from typing import Any, TypeVar, cast

from attrs import define as _attrs_define
from attrs import field as _attrs_field
from typing_extensions import Self

T = TypeVar("T", bound="ReplayDto")


@_attrs_define
class ReplayDto:
    """
    Attributes:
        context_id (str):
        fidelity (str): `exact` (hash verified), `partial` or `unavailable`.
        now_invalid (list[str]): Replayed records that are no longer current.
        reasons (list[str]):
        text (str):
    """

    context_id: str
    fidelity: str
    now_invalid: list[str]
    reasons: list[str]
    text: str
    additional_properties: dict[str, Any] = _attrs_field(init=False, factory=dict)

    def to_dict(self) -> dict[str, Any]:
        context_id = self.context_id

        fidelity = self.fidelity

        now_invalid = self.now_invalid

        reasons = self.reasons

        text = self.text

        field_dict: dict[str, Any] = {}
        field_dict.update(self.additional_properties)
        field_dict.update(
            {
                "context_id": context_id,
                "fidelity": fidelity,
                "now_invalid": now_invalid,
                "reasons": reasons,
                "text": text,
            }
        )

        return field_dict

    @classmethod
    def from_dict(cls, src_dict: Mapping[str, Any]) -> Self:
        d = dict(src_dict)
        context_id = d.pop("context_id")

        fidelity = d.pop("fidelity")

        now_invalid = cast(list[str], d.pop("now_invalid"))

        reasons = cast(list[str], d.pop("reasons"))

        text = d.pop("text")

        replay_dto = cls(
            context_id=context_id,
            fidelity=fidelity,
            now_invalid=now_invalid,
            reasons=reasons,
            text=text,
        )

        replay_dto.additional_properties = d
        return replay_dto

    @property
    def additional_keys(self) -> list[str]:
        return list(self.additional_properties.keys())

    def __getitem__(self, key: str) -> Any:
        return self.additional_properties[key]

    def __setitem__(self, key: str, value: Any) -> None:
        self.additional_properties[key] = value

    def __delitem__(self, key: str) -> None:
        del self.additional_properties[key]

    def __contains__(self, key: str) -> bool:
        return key in self.additional_properties
