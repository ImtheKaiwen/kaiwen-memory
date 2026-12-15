from __future__ import annotations

from collections.abc import Mapping
from typing import Any, TypeVar

from attrs import define as _attrs_define
from typing_extensions import Self

T = TypeVar("T", bound="RevokeConsentRequest")


@_attrs_define
class RevokeConsentRequest:
    """
    Attributes:
        client (str):
        conversation (str):
        principal_id (str):
    """

    client: str
    conversation: str
    principal_id: str

    def to_dict(self) -> dict[str, Any]:
        client = self.client

        conversation = self.conversation

        principal_id = self.principal_id

        field_dict: dict[str, Any] = {}

        field_dict.update(
            {
                "client": client,
                "conversation": conversation,
                "principal_id": principal_id,
            }
        )

        return field_dict

    @classmethod
    def from_dict(cls, src_dict: Mapping[str, Any]) -> Self:
        d = dict(src_dict)
        client = d.pop("client")

        conversation = d.pop("conversation")

        principal_id = d.pop("principal_id")

        revoke_consent_request = cls(
            client=client,
            conversation=conversation,
            principal_id=principal_id,
        )

        return revoke_consent_request
