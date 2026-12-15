from __future__ import annotations

from collections.abc import Mapping
from typing import TYPE_CHECKING, Any, TypeVar

from attrs import define as _attrs_define
from attrs import field as _attrs_field
from typing_extensions import Self

if TYPE_CHECKING:
    from ..models.sharing_policy_dto_bindings import SharingPolicyDtoBindings
    from ..models.sharing_policy_dto_labels import SharingPolicyDtoLabels
    from ..models.sharing_policy_dto_providers import SharingPolicyDtoProviders


T = TypeVar("T", bound="SharingPolicyDto")


@_attrs_define
class SharingPolicyDto:
    """
    Attributes:
        bindings (SharingPolicyDtoBindings):
        labels (SharingPolicyDtoLabels):
        providers (SharingPolicyDtoProviders):
        revision (int):
    """

    bindings: SharingPolicyDtoBindings
    labels: SharingPolicyDtoLabels
    providers: SharingPolicyDtoProviders
    revision: int
    additional_properties: dict[str, Any] = _attrs_field(init=False, factory=dict)

    def to_dict(self) -> dict[str, Any]:
        bindings = self.bindings.to_dict()

        labels = self.labels.to_dict()

        providers = self.providers.to_dict()

        revision = self.revision

        field_dict: dict[str, Any] = {}
        field_dict.update(self.additional_properties)
        field_dict.update(
            {
                "bindings": bindings,
                "labels": labels,
                "providers": providers,
                "revision": revision,
            }
        )

        return field_dict

    @classmethod
    def from_dict(cls, src_dict: Mapping[str, Any]) -> Self:
        from ..models.sharing_policy_dto_bindings import (
            SharingPolicyDtoBindings,
        )
        from ..models.sharing_policy_dto_labels import (
            SharingPolicyDtoLabels,
        )
        from ..models.sharing_policy_dto_providers import (
            SharingPolicyDtoProviders,
        )

        d = dict(src_dict)
        bindings = SharingPolicyDtoBindings.from_dict(d.pop("bindings"))

        labels = SharingPolicyDtoLabels.from_dict(d.pop("labels"))

        providers = SharingPolicyDtoProviders.from_dict(d.pop("providers"))

        revision = d.pop("revision")

        sharing_policy_dto = cls(
            bindings=bindings,
            labels=labels,
            providers=providers,
            revision=revision,
        )

        sharing_policy_dto.additional_properties = d
        return sharing_policy_dto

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
