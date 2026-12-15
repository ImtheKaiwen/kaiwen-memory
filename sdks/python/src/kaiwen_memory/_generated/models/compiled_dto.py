from __future__ import annotations

from collections.abc import Mapping
from typing import TYPE_CHECKING, Any, TypeVar

from attrs import define as _attrs_define
from attrs import field as _attrs_field
from typing_extensions import Self

if TYPE_CHECKING:
    from ..models.receipt_dto import ReceiptDto


T = TypeVar("T", bound="CompiledDto")


@_attrs_define
class CompiledDto:
    """
    Attributes:
        context_id (str):
        receipt (ReceiptDto):
        text (str):
    """

    context_id: str
    receipt: ReceiptDto
    text: str
    additional_properties: dict[str, Any] = _attrs_field(init=False, factory=dict)

    def to_dict(self) -> dict[str, Any]:
        context_id = self.context_id

        receipt = self.receipt.to_dict()

        text = self.text

        field_dict: dict[str, Any] = {}
        field_dict.update(self.additional_properties)
        field_dict.update(
            {
                "context_id": context_id,
                "receipt": receipt,
                "text": text,
            }
        )

        return field_dict

    @classmethod
    def from_dict(cls, src_dict: Mapping[str, Any]) -> Self:
        from ..models.receipt_dto import ReceiptDto

        d = dict(src_dict)
        context_id = d.pop("context_id")

        receipt = ReceiptDto.from_dict(d.pop("receipt"))

        text = d.pop("text")

        compiled_dto = cls(
            context_id=context_id,
            receipt=receipt,
            text=text,
        )

        compiled_dto.additional_properties = d
        return compiled_dto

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
