from __future__ import annotations

from collections.abc import Mapping
from typing import Any, TypeVar, cast

from attrs import define as _attrs_define
from attrs import field as _attrs_field
from typing_extensions import Self

from ..types import UNSET, Unset

T = TypeVar("T", bound="HandoffDto")


@_attrs_define
class HandoffDto:
    """
    Attributes:
        checkpoint_id (str):
        context_sha256 (str):
        destination (str):
        freshness (str):
        incomplete (bool):
        outdated (bool):
        reasons (list[str]):
        text (str): Contextual data only: it authorises nothing.
        context_id (None | str | Unset): The delivery receipt, if a session was named.
    """

    checkpoint_id: str
    context_sha256: str
    destination: str
    freshness: str
    incomplete: bool
    outdated: bool
    reasons: list[str]
    text: str
    context_id: None | str | Unset = UNSET
    additional_properties: dict[str, Any] = _attrs_field(init=False, factory=dict)

    def to_dict(self) -> dict[str, Any]:
        checkpoint_id = self.checkpoint_id

        context_sha256 = self.context_sha256

        destination = self.destination

        freshness = self.freshness

        incomplete = self.incomplete

        outdated = self.outdated

        reasons = self.reasons

        text = self.text

        context_id: None | str | Unset
        if isinstance(self.context_id, Unset):
            context_id = UNSET
        else:
            context_id = self.context_id

        field_dict: dict[str, Any] = {}
        field_dict.update(self.additional_properties)
        field_dict.update(
            {
                "checkpoint_id": checkpoint_id,
                "context_sha256": context_sha256,
                "destination": destination,
                "freshness": freshness,
                "incomplete": incomplete,
                "outdated": outdated,
                "reasons": reasons,
                "text": text,
            }
        )
        if context_id is not UNSET:
            field_dict["context_id"] = context_id

        return field_dict

    @classmethod
    def from_dict(cls, src_dict: Mapping[str, Any]) -> Self:
        d = dict(src_dict)
        checkpoint_id = d.pop("checkpoint_id")

        context_sha256 = d.pop("context_sha256")

        destination = d.pop("destination")

        freshness = d.pop("freshness")

        incomplete = d.pop("incomplete")

        outdated = d.pop("outdated")

        reasons = cast(list[str], d.pop("reasons"))

        text = d.pop("text")

        def _parse_context_id(data: object) -> None | str | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            return cast(None | str | Unset, data)

        context_id = _parse_context_id(d.pop("context_id", UNSET))

        handoff_dto = cls(
            checkpoint_id=checkpoint_id,
            context_sha256=context_sha256,
            destination=destination,
            freshness=freshness,
            incomplete=incomplete,
            outdated=outdated,
            reasons=reasons,
            text=text,
            context_id=context_id,
        )

        handoff_dto.additional_properties = d
        return handoff_dto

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
