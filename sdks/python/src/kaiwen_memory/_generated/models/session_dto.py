from __future__ import annotations

from collections.abc import Mapping
from typing import Any, TypeVar, cast

from attrs import define as _attrs_define
from attrs import field as _attrs_field
from typing_extensions import Self

from ..types import UNSET, Unset

T = TypeVar("T", bound="SessionDto")


@_attrs_define
class SessionDto:
    """
    Attributes:
        checkpoint_recommended (bool): A hint only; nothing is summarised automatically.
        client_type (str):
        created_at (str):
        epoch (int):
        id (str):
        last_activity_at (str):
        principal_id (str):
        revision (int):
        state (str):
        unsaved_events (int):
        project_id (None | str | Unset):
    """

    checkpoint_recommended: bool
    client_type: str
    created_at: str
    epoch: int
    id: str
    last_activity_at: str
    principal_id: str
    revision: int
    state: str
    unsaved_events: int
    project_id: None | str | Unset = UNSET
    additional_properties: dict[str, Any] = _attrs_field(init=False, factory=dict)

    def to_dict(self) -> dict[str, Any]:
        checkpoint_recommended = self.checkpoint_recommended

        client_type = self.client_type

        created_at = self.created_at

        epoch = self.epoch

        id = self.id

        last_activity_at = self.last_activity_at

        principal_id = self.principal_id

        revision = self.revision

        state = self.state

        unsaved_events = self.unsaved_events

        project_id: None | str | Unset
        if isinstance(self.project_id, Unset):
            project_id = UNSET
        else:
            project_id = self.project_id

        field_dict: dict[str, Any] = {}
        field_dict.update(self.additional_properties)
        field_dict.update(
            {
                "checkpoint_recommended": checkpoint_recommended,
                "client_type": client_type,
                "created_at": created_at,
                "epoch": epoch,
                "id": id,
                "last_activity_at": last_activity_at,
                "principal_id": principal_id,
                "revision": revision,
                "state": state,
                "unsaved_events": unsaved_events,
            }
        )
        if project_id is not UNSET:
            field_dict["project_id"] = project_id

        return field_dict

    @classmethod
    def from_dict(cls, src_dict: Mapping[str, Any]) -> Self:
        d = dict(src_dict)
        checkpoint_recommended = d.pop("checkpoint_recommended")

        client_type = d.pop("client_type")

        created_at = d.pop("created_at")

        epoch = d.pop("epoch")

        id = d.pop("id")

        last_activity_at = d.pop("last_activity_at")

        principal_id = d.pop("principal_id")

        revision = d.pop("revision")

        state = d.pop("state")

        unsaved_events = d.pop("unsaved_events")

        def _parse_project_id(data: object) -> None | str | Unset:
            if data is None:
                return data
            if isinstance(data, Unset):
                return data
            return cast(None | str | Unset, data)

        project_id = _parse_project_id(d.pop("project_id", UNSET))

        session_dto = cls(
            checkpoint_recommended=checkpoint_recommended,
            client_type=client_type,
            created_at=created_at,
            epoch=epoch,
            id=id,
            last_activity_at=last_activity_at,
            principal_id=principal_id,
            revision=revision,
            state=state,
            unsaved_events=unsaved_events,
            project_id=project_id,
        )

        session_dto.additional_properties = d
        return session_dto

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
