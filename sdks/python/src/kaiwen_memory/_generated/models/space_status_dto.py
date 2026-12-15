from __future__ import annotations

from collections.abc import Mapping
from typing import Any, TypeVar

from attrs import define as _attrs_define
from attrs import field as _attrs_field
from typing_extensions import Self

T = TypeVar("T", bound="SpaceStatusDto")


@_attrs_define
class SpaceStatusDto:
    """One embedding space of one workspace (workspace administrators only).

    Attributes:
        complete (bool):
        dead (int):
        dimension (int):
        expected (int):
        indexed (int):
        leased (int):
        pending (int):
        space_id (str):
        state (str): `building`, `active` or `retired`.
    """

    complete: bool
    dead: int
    dimension: int
    expected: int
    indexed: int
    leased: int
    pending: int
    space_id: str
    state: str
    additional_properties: dict[str, Any] = _attrs_field(init=False, factory=dict)

    def to_dict(self) -> dict[str, Any]:
        complete = self.complete

        dead = self.dead

        dimension = self.dimension

        expected = self.expected

        indexed = self.indexed

        leased = self.leased

        pending = self.pending

        space_id = self.space_id

        state = self.state

        field_dict: dict[str, Any] = {}
        field_dict.update(self.additional_properties)
        field_dict.update(
            {
                "complete": complete,
                "dead": dead,
                "dimension": dimension,
                "expected": expected,
                "indexed": indexed,
                "leased": leased,
                "pending": pending,
                "space_id": space_id,
                "state": state,
            }
        )

        return field_dict

    @classmethod
    def from_dict(cls, src_dict: Mapping[str, Any]) -> Self:
        d = dict(src_dict)
        complete = d.pop("complete")

        dead = d.pop("dead")

        dimension = d.pop("dimension")

        expected = d.pop("expected")

        indexed = d.pop("indexed")

        leased = d.pop("leased")

        pending = d.pop("pending")

        space_id = d.pop("space_id")

        state = d.pop("state")

        space_status_dto = cls(
            complete=complete,
            dead=dead,
            dimension=dimension,
            expected=expected,
            indexed=indexed,
            leased=leased,
            pending=pending,
            space_id=space_id,
            state=state,
        )

        space_status_dto.additional_properties = d
        return space_status_dto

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
