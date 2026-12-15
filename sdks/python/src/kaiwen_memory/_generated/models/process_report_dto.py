from __future__ import annotations

from collections.abc import Mapping
from typing import Any, TypeVar

from attrs import define as _attrs_define
from attrs import field as _attrs_field
from typing_extensions import Self

T = TypeVar("T", bound="ProcessReportDto")


@_attrs_define
class ProcessReportDto:
    """
    Attributes:
        claimed (int):
        committed (int):
        duplicates (int): Extracted statements that were already recorded.
        pending (int): Extracted statements waiting for the owner: NOT memory.
        processed (int):
        promoted (int): Extracted statements committed as memory records.
        quarantined (int):
        retried (int):
    """

    claimed: int
    committed: int
    duplicates: int
    pending: int
    processed: int
    promoted: int
    quarantined: int
    retried: int
    additional_properties: dict[str, Any] = _attrs_field(init=False, factory=dict)

    def to_dict(self) -> dict[str, Any]:
        claimed = self.claimed

        committed = self.committed

        duplicates = self.duplicates

        pending = self.pending

        processed = self.processed

        promoted = self.promoted

        quarantined = self.quarantined

        retried = self.retried

        field_dict: dict[str, Any] = {}
        field_dict.update(self.additional_properties)
        field_dict.update(
            {
                "claimed": claimed,
                "committed": committed,
                "duplicates": duplicates,
                "pending": pending,
                "processed": processed,
                "promoted": promoted,
                "quarantined": quarantined,
                "retried": retried,
            }
        )

        return field_dict

    @classmethod
    def from_dict(cls, src_dict: Mapping[str, Any]) -> Self:
        d = dict(src_dict)
        claimed = d.pop("claimed")

        committed = d.pop("committed")

        duplicates = d.pop("duplicates")

        pending = d.pop("pending")

        processed = d.pop("processed")

        promoted = d.pop("promoted")

        quarantined = d.pop("quarantined")

        retried = d.pop("retried")

        process_report_dto = cls(
            claimed=claimed,
            committed=committed,
            duplicates=duplicates,
            pending=pending,
            processed=processed,
            promoted=promoted,
            quarantined=quarantined,
            retried=retried,
        )

        process_report_dto.additional_properties = d
        return process_report_dto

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
