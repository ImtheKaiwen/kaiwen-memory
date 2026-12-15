from __future__ import annotations

from collections.abc import Mapping
from typing import Any, TypeVar

from attrs import define as _attrs_define
from typing_extensions import Self

T = TypeVar("T", bound="SpaceSpecDto")


@_attrs_define
class SpaceSpecDto:
    """The identity of an embedding space: every parameter that makes vectors comparable. A space is
    created once from a verified local model package (`kaiwen-memory index create-space`) and
    never changes.

        Attributes:
            chunking_version (str):
            dimension (int):
            model (str):
            model_sha256 (str):
            normalization (str):
            pooling (str):
            precision (str):
            prompt_template (str):
    """

    chunking_version: str
    dimension: int
    model: str
    model_sha256: str
    normalization: str
    pooling: str
    precision: str
    prompt_template: str

    def to_dict(self) -> dict[str, Any]:
        chunking_version = self.chunking_version

        dimension = self.dimension

        model = self.model

        model_sha256 = self.model_sha256

        normalization = self.normalization

        pooling = self.pooling

        precision = self.precision

        prompt_template = self.prompt_template

        field_dict: dict[str, Any] = {}

        field_dict.update(
            {
                "chunking_version": chunking_version,
                "dimension": dimension,
                "model": model,
                "model_sha256": model_sha256,
                "normalization": normalization,
                "pooling": pooling,
                "precision": precision,
                "prompt_template": prompt_template,
            }
        )

        return field_dict

    @classmethod
    def from_dict(cls, src_dict: Mapping[str, Any]) -> Self:
        d = dict(src_dict)
        chunking_version = d.pop("chunking_version")

        dimension = d.pop("dimension")

        model = d.pop("model")

        model_sha256 = d.pop("model_sha256")

        normalization = d.pop("normalization")

        pooling = d.pop("pooling")

        precision = d.pop("precision")

        prompt_template = d.pop("prompt_template")

        space_spec_dto = cls(
            chunking_version=chunking_version,
            dimension=dimension,
            model=model,
            model_sha256=model_sha256,
            normalization=normalization,
            pooling=pooling,
            precision=precision,
            prompt_template=prompt_template,
        )

        return space_spec_dto
