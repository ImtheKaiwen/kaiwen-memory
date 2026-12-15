from __future__ import annotations

from collections.abc import Mapping
from typing import Any, TypeVar

from attrs import define as _attrs_define
from typing_extensions import Self

T = TypeVar("T", bound="GrantConsentRequest")


@_attrs_define
class GrantConsentRequest:
    """The owner allows one client conversation. The vault issues the generation.

    Attributes:
        capture (bool):
        client (str):
        conversation (str): Opaque hexadecimal identifier of the client conversation.
        principal_id (str): The agent principal the conversation acts as.
        read (bool):
    """

    capture: bool
    client: str
    conversation: str
    principal_id: str
    read: bool

    def to_dict(self) -> dict[str, Any]:
        capture = self.capture

        client = self.client

        conversation = self.conversation

        principal_id = self.principal_id

        read = self.read

        field_dict: dict[str, Any] = {}

        field_dict.update(
            {
                "capture": capture,
                "client": client,
                "conversation": conversation,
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

        principal_id = d.pop("principal_id")

        read = d.pop("read")

        grant_consent_request = cls(
            capture=capture,
            client=client,
            conversation=conversation,
            principal_id=principal_id,
            read=read,
        )

        return grant_consent_request
