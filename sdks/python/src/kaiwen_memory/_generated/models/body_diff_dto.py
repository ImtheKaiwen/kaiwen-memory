from __future__ import annotations

from collections.abc import Mapping
from typing import TYPE_CHECKING, Any, TypeVar, cast

from attrs import define as _attrs_define
from attrs import field as _attrs_field
from typing_extensions import Self

from ..types import UNSET, Unset

if TYPE_CHECKING:
    from ..models.field_change_dto import FieldChangeDto
    from ..models.line_op_dto import LineOpDto


T = TypeVar("T", bound="BodyDiffDto")


@_attrs_define
class BodyDiffDto:
    """
    Attributes:
        content_lines_omitted (bool):
        fields (list[FieldChangeDto]):
        semantic (bool): A field that changes the meaning of the memory changed (drives dependency invalidation).
        content_lines (list[LineOpDto] | None | Unset):
    """

    content_lines_omitted: bool
    fields: list[FieldChangeDto]
    semantic: bool
    content_lines: list[LineOpDto] | None | Unset = UNSET
    additional_properties: dict[str, Any] = _attrs_field(init=False, factory=dict)

    def to_dict(self) -> dict[str, Any]:
        content_lines_omitted = self.content_lines_omitted

        fields = []
        for fields_item_data in self.fields:
            fields_item = fields_item_data.to_dict()
            fields.append(fields_item)

        semantic = self.semantic

        content_lines: list[dict[str, Any]] | None | Unset
        if isinstance(self.content_lines, Unset):
            content_lines = UNSET
        elif isinstance(self.content_lines, list):
            content_lines = []
            for content_lines_type_0_item_data in self.content_lines:
                content_lines_type_0_item = content_lines_type_0_item_data.to_dict()
                content_lines.append(content_lines_type_0_item)

        else:
            content_lines = self.content_lines

        field_dict: dict[str, Any] = {}
        field_dict.update(self.additional_properties)
        field_dict.update(
            {
                "content_lines_omitted": content_lines_omitted,
                "fields": fields,
                "semantic": semantic,
            }
        )
        if content_lines is not UNSET:
            field_dict["content_lines"] = content_lines

        return field_dict

    @classmethod
    def from_dict(cls, src_dict: Mapping[str, Any]) -> Self:
        from ..models.field_change_dto import FieldChangeDto
        from ..models.line_op_dto import LineOpDto

        d = dict(src_dict)
        content_lines_omitted = d.pop("content_lines_omitted")

        fields = []
        _fields = d.pop("fields")
        for fields_item_data in _fields:
            fields_item = FieldChangeDto.from_dict(fields_item_data)

            fields.append(fields_item)

        semantic = d.pop("semantic")

        def _parse_content_lines(data: object) -> list[LineOpDto] | None | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            try:
                if not isinstance(data, list):
                    raise TypeError()
                content_lines_type_0 = []
                _content_lines_type_0 = data
                for content_lines_type_0_item_data in _content_lines_type_0:
                    content_lines_type_0_item = LineOpDto.from_dict(
                        content_lines_type_0_item_data
                    )

                    content_lines_type_0.append(content_lines_type_0_item)

                return content_lines_type_0
            except (TypeError, ValueError, AttributeError, KeyError):
                pass
            return cast(list[LineOpDto] | None | Unset, data)

        content_lines = _parse_content_lines(d.pop("content_lines", UNSET))

        body_diff_dto = cls(
            content_lines_omitted=content_lines_omitted,
            fields=fields,
            semantic=semantic,
            content_lines=content_lines,
        )

        body_diff_dto.additional_properties = d
        return body_diff_dto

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
