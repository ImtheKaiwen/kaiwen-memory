from __future__ import annotations

from collections.abc import Mapping
from typing import Any, TypeVar

from attrs import define as _attrs_define
from attrs import field as _attrs_field
from typing_extensions import Self

T = TypeVar("T", bound="ConsentDto")


@_attrs_define
class ConsentDto:
    """
    Attributes:
        capture (bool):
        client (str):
        conversation (str):
        generation (str):
        granted_at (str):
        granted_by (str):
        principal_id (str):
        read (bool):
    """

    capture: bool
    client: str
    conversation: str
    generation: str
    granted_at: str
    granted_by: str
    principal_id: str
    read: bool
    additional_properties: dict[str, Any] = _attrs_field(init=False, factory=dict)

    def to_dict(self) -> dict[str, Any]:
        capture = self.capture

        client = self.client

        conversation = self.conversation

        generation = self.generation

        granted_at = self.granted_at

        granted_by = self.granted_by

        principal_id = self.principal_id

        read = self.read

        field_dict: dict[str, Any] = {}
        field_dict.update(self.additional_properties)
        field_dict.update(
            {
                "capture": capture,
                "client": client,
                "conversation": conversation,
                "generation": generation,
                "granted_at": granted_at,
                "granted_by": granted_by,
                "principal_id": principal_id,
                "read": read,
            }
        )

        return field_dict

    @classmethod
    def from_dict(cls, src_dict: Mapping[str, Any]) -> Self:
        d = dict(src_dict)
        capture = d.pop("capture")

        client = d.pop("client")

        conversation = d.pop("conversation")

        generation = d.pop("generation")

        granted_at = d.pop("granted_at")

        granted_by = d.pop("granted_by")

        principal_id = d.pop("principal_id")

        read = d.pop("read")

        consent_dto = cls(
            capture=capture,
            client=client,
            conversation=conversation,
            generation=generation,
            granted_at=granted_at,
            granted_by=granted_by,
            principal_id=principal_id,
            read=read,
        )

        consent_dto.additional_properties = d
        return consent_dto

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
