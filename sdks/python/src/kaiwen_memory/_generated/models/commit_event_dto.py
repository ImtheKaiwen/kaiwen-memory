from __future__ import annotations

from collections.abc import Mapping
from typing import TYPE_CHECKING, Any, TypeVar, cast

from attrs import define as _attrs_define
from attrs import field as _attrs_field
from typing_extensions import Self

from ..types import UNSET, Unset

if TYPE_CHECKING:
    from ..models.commit_event_dto_detail import CommitEventDtoDetail


T = TypeVar("T", bound="CommitEventDto")


@_attrs_define
class CommitEventDto:
    """
    Attributes:
        detail (CommitEventDtoDetail):
        kind (str): `evidence_added`, `evidence_state`, `relation_added`, `relation_removed`,
            `validity_marked`, `validity_cleared`.
        ref_id (str):
        memory_id (None | str | Unset):
    """

    detail: CommitEventDtoDetail
    kind: str
    ref_id: str
    memory_id: None | str | Unset = UNSET
    additional_properties: dict[str, Any] = _attrs_field(init=False, factory=dict)

    def to_dict(self) -> dict[str, Any]:
        detail = self.detail.to_dict()

        kind = self.kind

        ref_id = self.ref_id

        memory_id: None | str | Unset
        if isinstance(self.memory_id, Unset):
            memory_id = UNSET
        else:
            memory_id = self.memory_id

        field_dict: dict[str, Any] = {}
        field_dict.update(self.additional_properties)
        field_dict.update(
            {
                "detail": detail,
                "kind": kind,
                "ref_id": ref_id,
            }
        )
        if memory_id is not UNSET:
            field_dict["memory_id"] = memory_id

        return field_dict

    @classmethod
    def from_dict(cls, src_dict: Mapping[str, Any]) -> Self:
        from ..models.commit_event_dto_detail import (
            CommitEventDtoDetail,
        )

        d = dict(src_dict)
        detail = CommitEventDtoDetail.from_dict(d.pop("detail"))

        kind = d.pop("kind")

        ref_id = d.pop("ref_id")

        def _parse_memory_id(data: object) -> None | str | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            return cast(None | str | Unset, data)

        memory_id = _parse_memory_id(d.pop("memory_id", UNSET))

        commit_event_dto = cls(
            detail=detail,
            kind=kind,
            ref_id=ref_id,
            memory_id=memory_id,
        )

        commit_event_dto.additional_properties = d
        return commit_event_dto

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
