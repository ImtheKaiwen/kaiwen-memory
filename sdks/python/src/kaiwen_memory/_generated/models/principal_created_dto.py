from __future__ import annotations

from collections.abc import Mapping
from typing import TYPE_CHECKING, Any, TypeVar

from attrs import define as _attrs_define
from attrs import field as _attrs_field
from typing_extensions import Self

if TYPE_CHECKING:
    from ..models.principal_dto import PrincipalDto


T = TypeVar("T", bound="PrincipalCreatedDto")


@_attrs_define
class PrincipalCreatedDto:
    """
    Attributes:
        principal (PrincipalDto):
        token (str): Shown exactly once; only a hash is stored.
    """

    principal: PrincipalDto
    token: str
    additional_properties: dict[str, Any] = _attrs_field(init=False, factory=dict)

    def to_dict(self) -> dict[str, Any]:
        principal = self.principal.to_dict()

        token = self.token

        field_dict: dict[str, Any] = {}
        field_dict.update(self.additional_properties)
        field_dict.update(
            {
                "principal": principal,
                "token": token,
            }
        )

        return field_dict

    @classmethod
    def from_dict(cls, src_dict: Mapping[str, Any]) -> Self:
        from ..models.principal_dto import PrincipalDto

        d = dict(src_dict)
        principal = PrincipalDto.from_dict(d.pop("principal"))

        token = d.pop("token")

        principal_created_dto = cls(
            principal=principal,
            token=token,
        )

        principal_created_dto.additional_properties = d
        return principal_created_dto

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
