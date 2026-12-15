from __future__ import annotations

from collections.abc import Mapping
from typing import Any, TypeVar

from attrs import define as _attrs_define
from typing_extensions import Self

T = TypeVar("T", bound="MemoryRefDto")


@_attrs_define
class MemoryRefDto:
    """
    Attributes:
        memory_id (str):
        revision (int):
    """

    memory_id: str
    revision: int

    def to_dict(self) -> dict[str, Any]:
        memory_id = self.memory_id

        revision = self.revision

        field_dict: dict[str, Any] = {}

        field_dict.update(
            {
                "memory_id": memory_id,
                "revision": revision,
            }
        )

        return field_dict

    @classmethod
    def from_dict(cls, src_dict: Mapping[str, Any]) -> Self:
        d = dict(src_dict)
        memory_id = d.pop("memory_id")

        revision = d.pop("revision")

        memory_ref_dto = cls(
            memory_id=memory_id,
            revision=revision,
        )

        return memory_ref_dto
