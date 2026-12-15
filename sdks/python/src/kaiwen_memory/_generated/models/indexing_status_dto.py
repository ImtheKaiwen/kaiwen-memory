from __future__ import annotations

from collections.abc import Mapping
from typing import Any, TypeVar, cast

from attrs import define as _attrs_define
from attrs import field as _attrs_field
from typing_extensions import Self

from ..types import UNSET, Unset

T = TypeVar("T", bound="IndexingStatusDto")


@_attrs_define
class IndexingStatusDto:
    """The daemon-wide background indexing worker (vault owner / human administrator only). Holds no
    path, credential or memory content.

        Attributes:
            batches (int):
            claimed (int):
            enabled (bool): `false`: lexical-only operation, no worker exists.
            failed (int):
            lease_lost (int):
            loads (int):
            obsolete (int):
            pending (int):
            reasons (list[str]): Stable machine-readable reason codes of the last decision.
            state (str): `disabled`, `idle`, `running`, `paused`, `pressure_paused`, `lexical_fallback`,
                `load_failed`, `store_failed`, `failed` (never started) or `stopped`.
            stored (int):
            unloads (int):
            model (None | str | Unset): `not_loaded`, `loaded` or `active`; absent when no worker exists.
            space_id (None | str | Unset):
    """

    batches: int
    claimed: int
    enabled: bool
    failed: int
    lease_lost: int
    loads: int
    obsolete: int
    pending: int
    reasons: list[str]
    state: str
    stored: int
    unloads: int
    model: None | str | Unset = UNSET
    space_id: None | str | Unset = UNSET
    additional_properties: dict[str, Any] = _attrs_field(init=False, factory=dict)

    def to_dict(self) -> dict[str, Any]:
        batches = self.batches

        claimed = self.claimed

        enabled = self.enabled

        failed = self.failed

        lease_lost = self.lease_lost

        loads = self.loads

        obsolete = self.obsolete

        pending = self.pending

        reasons = self.reasons

        state = self.state

        stored = self.stored

        unloads = self.unloads

        model: None | str | Unset
        if isinstance(self.model, Unset):
            model = UNSET
        else:
            model = self.model

        space_id: None | str | Unset
        if isinstance(self.space_id, Unset):
            space_id = UNSET
        else:
            space_id = self.space_id

        field_dict: dict[str, Any] = {}
        field_dict.update(self.additional_properties)
        field_dict.update(
            {
                "batches": batches,
                "claimed": claimed,
                "enabled": enabled,
                "failed": failed,
                "lease_lost": lease_lost,
                "loads": loads,
                "obsolete": obsolete,
                "pending": pending,
                "reasons": reasons,
                "state": state,
                "stored": stored,
                "unloads": unloads,
            }
        )
        if model is not UNSET:
            field_dict["model"] = model
        if space_id is not UNSET:
            field_dict["space_id"] = space_id

        return field_dict

    @classmethod
    def from_dict(cls, src_dict: Mapping[str, Any]) -> Self:
        d = dict(src_dict)
        batches = d.pop("batches")

        claimed = d.pop("claimed")

        enabled = d.pop("enabled")

        failed = d.pop("failed")

        lease_lost = d.pop("lease_lost")

        loads = d.pop("loads")

        obsolete = d.pop("obsolete")

        pending = d.pop("pending")

        reasons = cast(list[str], d.pop("reasons"))

        state = d.pop("state")

        stored = d.pop("stored")

        unloads = d.pop("unloads")

        def _parse_model(data: object) -> None | str | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            return cast(None | str | Unset, data)

        model = _parse_model(d.pop("model", UNSET))

        def _parse_space_id(data: object) -> None | str | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            return cast(None | str | Unset, data)

        space_id = _parse_space_id(d.pop("space_id", UNSET))

        indexing_status_dto = cls(
            batches=batches,
            claimed=claimed,
            enabled=enabled,
            failed=failed,
            lease_lost=lease_lost,
            loads=loads,
            obsolete=obsolete,
            pending=pending,
            reasons=reasons,
            state=state,
            stored=stored,
            unloads=unloads,
            model=model,
            space_id=space_id,
        )

        indexing_status_dto.additional_properties = d
        return indexing_status_dto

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
