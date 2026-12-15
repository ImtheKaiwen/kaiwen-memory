from __future__ import annotations

from collections.abc import Mapping
from typing import Any, TypeVar

from attrs import define as _attrs_define
from attrs import field as _attrs_field
from typing_extensions import Self

T = TypeVar("T", bound="EvidenceSummaryDto")


@_attrs_define
class EvidenceSummaryDto:
    """
    Attributes:
        asserted (int):
        integrity_checked (int):
        rejected (int):
        tool_verified (bool): Derived: a verified tool/test result is bound to the CURRENT revision.
        total (int):
        user_approved (int):
        verified (int):
    """

    asserted: int
    integrity_checked: int
    rejected: int
    tool_verified: bool
    total: int
    user_approved: int
    verified: int
    additional_properties: dict[str, Any] = _attrs_field(init=False, factory=dict)

    def to_dict(self) -> dict[str, Any]:
        asserted = self.asserted

        integrity_checked = self.integrity_checked

        rejected = self.rejected

        tool_verified = self.tool_verified

        total = self.total

        user_approved = self.user_approved

        verified = self.verified

        field_dict: dict[str, Any] = {}
        field_dict.update(self.additional_properties)
        field_dict.update(
            {
                "asserted": asserted,
                "integrity_checked": integrity_checked,
                "rejected": rejected,
                "tool_verified": tool_verified,
                "total": total,
                "user_approved": user_approved,
                "verified": verified,
            }
        )

        return field_dict

    @classmethod
    def from_dict(cls, src_dict: Mapping[str, Any]) -> Self:
        d = dict(src_dict)
        asserted = d.pop("asserted")

        integrity_checked = d.pop("integrity_checked")

        rejected = d.pop("rejected")

        tool_verified = d.pop("tool_verified")

        total = d.pop("total")

        user_approved = d.pop("user_approved")

        verified = d.pop("verified")

        evidence_summary_dto = cls(
            asserted=asserted,
            integrity_checked=integrity_checked,
            rejected=rejected,
            tool_verified=tool_verified,
            total=total,
            user_approved=user_approved,
            verified=verified,
        )

        evidence_summary_dto.additional_properties = d
        return evidence_summary_dto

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
