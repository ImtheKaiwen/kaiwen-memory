from __future__ import annotations

from collections.abc import Mapping
from typing import Any, TypeVar, cast

from attrs import define as _attrs_define
from attrs import field as _attrs_field
from typing_extensions import Self

T = TypeVar("T", bound="ImpactNodeDto")


@_attrs_define
class ImpactNodeDto:
    """
    Attributes:
        already_marked (bool):
        current_validity (str):
        depth (int):
        memory_id (str):
        path (list[str]):
        protected (bool): Carries user authority or is confirmed: it will be flagged for review, never rewritten.
        reason (str):
        title (str):
    """

    already_marked: bool
    current_validity: str
    depth: int
    memory_id: str
    path: list[str]
    protected: bool
    reason: str
    title: str
    additional_properties: dict[str, Any] = _attrs_field(init=False, factory=dict)

    def to_dict(self) -> dict[str, Any]:
        already_marked = self.already_marked

        current_validity = self.current_validity

        depth = self.depth

        memory_id = self.memory_id

        path = self.path

        protected = self.protected

        reason = self.reason

        title = self.title

        field_dict: dict[str, Any] = {}
        field_dict.update(self.additional_properties)
        field_dict.update(
            {
                "already_marked": already_marked,
                "current_validity": current_validity,
                "depth": depth,
                "memory_id": memory_id,
                "path": path,
                "protected": protected,
                "reason": reason,
                "title": title,
            }
        )

        return field_dict

    @classmethod
    def from_dict(cls, src_dict: Mapping[str, Any]) -> Self:
        d = dict(src_dict)
        already_marked = d.pop("already_marked")

        current_validity = d.pop("current_validity")

        depth = d.pop("depth")

        memory_id = d.pop("memory_id")

        path = cast(list[str], d.pop("path"))

        protected = d.pop("protected")

        reason = d.pop("reason")

        title = d.pop("title")

        impact_node_dto = cls(
            already_marked=already_marked,
            current_validity=current_validity,
            depth=depth,
            memory_id=memory_id,
            path=path,
            protected=protected,
            reason=reason,
            title=title,
        )

        impact_node_dto.additional_properties = d
        return impact_node_dto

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
