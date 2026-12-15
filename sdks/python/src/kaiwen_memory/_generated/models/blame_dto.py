from __future__ import annotations

from collections.abc import Mapping
from typing import TYPE_CHECKING, Any, TypeVar, cast

from attrs import define as _attrs_define
from attrs import field as _attrs_field
from typing_extensions import Self

from ..types import UNSET, Unset

if TYPE_CHECKING:
    from ..models.blame_dto_value_type_0 import BlameDtoValueType0


T = TypeVar("T", bound="BlameDto")


@_attrs_define
class BlameDto:
    """
    Attributes:
        at (str):
        author (str):
        commit_id (str):
        commit_seq (int):
        field (str):
        message (str):
        revision (int): Revision in which the field took its current value.
        value (BlameDtoValueType0 | None | Unset):
    """

    at: str
    author: str
    commit_id: str
    commit_seq: int
    field: str
    message: str
    revision: int
    value: BlameDtoValueType0 | None | Unset = UNSET
    additional_properties: dict[str, Any] = _attrs_field(init=False, factory=dict)

    def to_dict(self) -> dict[str, Any]:
        from ..models.blame_dto_value_type_0 import BlameDtoValueType0

        at = self.at

        author = self.author

        commit_id = self.commit_id

        commit_seq = self.commit_seq

        field = self.field

        message = self.message

        revision = self.revision

        value: dict[str, Any] | None | Unset
        if isinstance(self.value, Unset):
            value = UNSET
        elif isinstance(self.value, BlameDtoValueType0):
            value = self.value.to_dict()
        else:
            value = self.value

        field_dict: dict[str, Any] = {}
        field_dict.update(self.additional_properties)
        field_dict.update(
            {
                "at": at,
                "author": author,
                "commit_id": commit_id,
                "commit_seq": commit_seq,
                "field": field,
                "message": message,
                "revision": revision,
            }
        )
        if value is not UNSET:
            field_dict["value"] = value

        return field_dict

    @classmethod
    def from_dict(cls, src_dict: Mapping[str, Any]) -> Self:
        from ..models.blame_dto_value_type_0 import BlameDtoValueType0

        d = dict(src_dict)
        at = d.pop("at")

        author = d.pop("author")

        commit_id = d.pop("commit_id")

        commit_seq = d.pop("commit_seq")

        field = d.pop("field")

        message = d.pop("message")

        revision = d.pop("revision")

        def _parse_value(data: object) -> BlameDtoValueType0 | None | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            try:
                if not isinstance(data, dict):
                    raise TypeError()
                value_type_0 = BlameDtoValueType0.from_dict(data)

                return value_type_0
            except (TypeError, ValueError, AttributeError, KeyError):
                pass
            return cast(BlameDtoValueType0 | None | Unset, data)

        value = _parse_value(d.pop("value", UNSET))

        blame_dto = cls(
            at=at,
            author=author,
            commit_id=commit_id,
            commit_seq=commit_seq,
            field=field,
            message=message,
            revision=revision,
            value=value,
        )

        blame_dto.additional_properties = d
        return blame_dto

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
