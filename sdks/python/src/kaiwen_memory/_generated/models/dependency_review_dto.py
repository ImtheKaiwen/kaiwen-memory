from __future__ import annotations

from collections.abc import Mapping
from typing import TYPE_CHECKING, Any, TypeVar

from attrs import define as _attrs_define
from attrs import field as _attrs_field
from typing_extensions import Self

if TYPE_CHECKING:
    from ..models.review_dependent_dto import ReviewDependentDto


T = TypeVar("T", bound="DependencyReviewDto")


@_attrs_define
class DependencyReviewDto:
    """Records that depend on a memory and are `needs_review`. They are NOT current facts and ordinary
    current-only search does not return them. Only records the caller may receive are considered.

        Attributes:
            complete (bool): True: every dependent you may see was examined and every one found is listed. False: the
                list or the traversal was cut off, so absence proves nothing.
            dependents (list[ReviewDependentDto]):
            needs_review_count (int): Found dependents awaiting review; a lower bound when `complete` is false.
    """

    complete: bool
    dependents: list[ReviewDependentDto]
    needs_review_count: int
    additional_properties: dict[str, Any] = _attrs_field(init=False, factory=dict)

    def to_dict(self) -> dict[str, Any]:
        complete = self.complete

        dependents = []
        for dependents_item_data in self.dependents:
            dependents_item = dependents_item_data.to_dict()
            dependents.append(dependents_item)

        needs_review_count = self.needs_review_count

        field_dict: dict[str, Any] = {}
        field_dict.update(self.additional_properties)
        field_dict.update(
            {
                "complete": complete,
                "dependents": dependents,
                "needs_review_count": needs_review_count,
            }
        )

        return field_dict

    @classmethod
    def from_dict(cls, src_dict: Mapping[str, Any]) -> Self:
        from ..models.review_dependent_dto import ReviewDependentDto

        d = dict(src_dict)
        complete = d.pop("complete")

        dependents = []
        _dependents = d.pop("dependents")
        for dependents_item_data in _dependents:
            dependents_item = ReviewDependentDto.from_dict(dependents_item_data)

            dependents.append(dependents_item)

        needs_review_count = d.pop("needs_review_count")

        dependency_review_dto = cls(
            complete=complete,
            dependents=dependents,
            needs_review_count=needs_review_count,
        )

        dependency_review_dto.additional_properties = d
        return dependency_review_dto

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
