from __future__ import annotations

from collections.abc import Mapping
from typing import TYPE_CHECKING, Any, TypeVar, cast

from attrs import define as _attrs_define
from attrs import field as _attrs_field
from typing_extensions import Self

from ..types import UNSET, Unset

if TYPE_CHECKING:
    from ..models.dependency_review_dto import DependencyReviewDto


T = TypeVar("T", bound="ContextItemDto")


@_attrs_define
class ContextItemDto:
    """
    Attributes:
        label (str):
        mandatory (bool):
        memory_id (str):
        reason (str):
        revision (int):
        supports (list[str]):
        dependency_review (DependencyReviewDto | None | Unset):
    """

    label: str
    mandatory: bool
    memory_id: str
    reason: str
    revision: int
    supports: list[str]
    dependency_review: DependencyReviewDto | None | Unset = UNSET
    additional_properties: dict[str, Any] = _attrs_field(init=False, factory=dict)

    def to_dict(self) -> dict[str, Any]:
        from ..models.dependency_review_dto import DependencyReviewDto

        label = self.label

        mandatory = self.mandatory

        memory_id = self.memory_id

        reason = self.reason

        revision = self.revision

        supports = self.supports

        dependency_review: dict[str, Any] | None | Unset
        if isinstance(self.dependency_review, Unset):
            dependency_review = UNSET
        elif isinstance(self.dependency_review, DependencyReviewDto):
            dependency_review = self.dependency_review.to_dict()
        else:
            dependency_review = self.dependency_review

        field_dict: dict[str, Any] = {}
        field_dict.update(self.additional_properties)
        field_dict.update(
            {
                "label": label,
                "mandatory": mandatory,
                "memory_id": memory_id,
                "reason": reason,
                "revision": revision,
                "supports": supports,
            }
        )
        if dependency_review is not UNSET:
            field_dict["dependency_review"] = dependency_review

        return field_dict

    @classmethod
    def from_dict(cls, src_dict: Mapping[str, Any]) -> Self:
        from ..models.dependency_review_dto import DependencyReviewDto

        d = dict(src_dict)
        label = d.pop("label")

        mandatory = d.pop("mandatory")

        memory_id = d.pop("memory_id")

        reason = d.pop("reason")

        revision = d.pop("revision")

        supports = cast(list[str], d.pop("supports"))

        def _parse_dependency_review(
            data: object,
        ) -> DependencyReviewDto | None | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            try:
                if not isinstance(data, dict):
                    raise TypeError()
                dependency_review_type_1 = DependencyReviewDto.from_dict(data)

                return dependency_review_type_1
            except (TypeError, ValueError, AttributeError, KeyError):
                pass
            return cast(DependencyReviewDto | None | Unset, data)

        dependency_review = _parse_dependency_review(d.pop("dependency_review", UNSET))

        context_item_dto = cls(
            label=label,
            mandatory=mandatory,
            memory_id=memory_id,
            reason=reason,
            revision=revision,
            supports=supports,
            dependency_review=dependency_review,
        )

        context_item_dto.additional_properties = d
        return context_item_dto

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
