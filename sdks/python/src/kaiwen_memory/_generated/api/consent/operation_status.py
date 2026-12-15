from http import HTTPStatus
from typing import Any
from urllib.parse import quote

import httpx2

from ... import errors
from ...client import AuthenticatedClient, Client
from ...models.error_body import ErrorBody
from ...models.operation_status_dto import OperationStatusDto
from ...types import UNSET, Response


def _get_kwargs(
    workspace_id: str,
    operation_id: str,
    *,
    principal_id: str,
    client_query: str,
    conversation: str,
) -> dict[str, Any]:

    params: dict[str, Any] = {}

    params["principal_id"] = principal_id

    params["client"] = client_query

    params["conversation"] = conversation

    params = {k: v for k, v in params.items() if v is not UNSET and v is not None}

    _kwargs: dict[str, Any] = {
        "method": "get",
        "url": "/v1/workspaces/{workspace_id}/operations/{operation_id}".format(
            workspace_id=quote(str(workspace_id), safe=""),
            operation_id=quote(str(operation_id), safe=""),
        ),
        "params": params,
    }

    return _kwargs


def _parse_response(
    *, client: AuthenticatedClient | Client, response: httpx2.Response
) -> ErrorBody | OperationStatusDto | None:
    if response.status_code == 200:
        response_200 = OperationStatusDto.from_dict(response.json())

        return response_200

    if response.status_code == 400:
        response_400 = ErrorBody.from_dict(response.json())

        return response_400

    if response.status_code == 401:
        response_401 = ErrorBody.from_dict(response.json())

        return response_401

    if response.status_code == 403:
        response_403 = ErrorBody.from_dict(response.json())

        return response_403

    if response.status_code == 404:
        response_404 = ErrorBody.from_dict(response.json())

        return response_404

    if response.status_code == 429:
        response_429 = ErrorBody.from_dict(response.json())

        return response_429

    if response.status_code == 503:
        response_503 = ErrorBody.from_dict(response.json())

        return response_503

    if client.raise_on_unexpected_status:
        raise errors.UnexpectedStatus(response.status_code, response.content)
    else:
        return None


def _build_response(
    *, client: AuthenticatedClient | Client, response: httpx2.Response
) -> Response[ErrorBody | OperationStatusDto]:
    return Response(
        status_code=HTTPStatus(response.status_code),
        content=response.content,
        headers=response.headers,
        parsed=_parse_response(client=client, response=response),
    )


def sync_detailed(
    workspace_id: str,
    operation_id: str,
    *,
    client: AuthenticatedClient,
    principal_id: str,
    client_query: str,
    conversation: str,
) -> Response[ErrorBody | OperationStatusDto]:
    """Whether a logical operation completed (user administrator). Identities only.

    Args:
        workspace_id (str):
        operation_id (str):
        principal_id (str):
        client_query (str):
        conversation (str):

    Raises:
        errors.UnexpectedStatus: If the server returns an undocumented status code and Client.raise_on_unexpected_status is True.
        httpx2.TimeoutException: If the request takes longer than Client.timeout.

    Returns:
        Response[ErrorBody | OperationStatusDto]
    """

    kwargs = _get_kwargs(
        workspace_id=workspace_id,
        operation_id=operation_id,
        principal_id=principal_id,
        client_query=client_query,
        conversation=conversation,
    )

    response = client.get_httpx_client().request(
        **kwargs,
    )

    return _build_response(client=client, response=response)


def sync(
    workspace_id: str,
    operation_id: str,
    *,
    client: AuthenticatedClient,
    principal_id: str,
    client_query: str,
    conversation: str,
) -> ErrorBody | OperationStatusDto | None:
    """Whether a logical operation completed (user administrator). Identities only.

    Args:
        workspace_id (str):
        operation_id (str):
        principal_id (str):
        client_query (str):
        conversation (str):

    Raises:
        errors.UnexpectedStatus: If the server returns an undocumented status code and Client.raise_on_unexpected_status is True.
        httpx2.TimeoutException: If the request takes longer than Client.timeout.

    Returns:
        ErrorBody | OperationStatusDto
    """

    return sync_detailed(
        workspace_id=workspace_id,
        operation_id=operation_id,
        client=client,
        principal_id=principal_id,
        client_query=client_query,
        conversation=conversation,
    ).parsed


async def asyncio_detailed(
    workspace_id: str,
    operation_id: str,
    *,
    client: AuthenticatedClient,
    principal_id: str,
    client_query: str,
    conversation: str,
) -> Response[ErrorBody | OperationStatusDto]:
    """Whether a logical operation completed (user administrator). Identities only.

    Args:
        workspace_id (str):
        operation_id (str):
        principal_id (str):
        client_query (str):
        conversation (str):

    Raises:
        errors.UnexpectedStatus: If the server returns an undocumented status code and Client.raise_on_unexpected_status is True.
        httpx2.TimeoutException: If the request takes longer than Client.timeout.

    Returns:
        Response[ErrorBody | OperationStatusDto]
    """

    kwargs = _get_kwargs(
        workspace_id=workspace_id,
        operation_id=operation_id,
        principal_id=principal_id,
        client_query=client_query,
        conversation=conversation,
    )

    response = await client.get_async_httpx_client().request(**kwargs)

    return _build_response(client=client, response=response)


async def asyncio(
    workspace_id: str,
    operation_id: str,
    *,
    client: AuthenticatedClient,
    principal_id: str,
    client_query: str,
    conversation: str,
) -> ErrorBody | OperationStatusDto | None:
    """Whether a logical operation completed (user administrator). Identities only.

    Args:
        workspace_id (str):
        operation_id (str):
        principal_id (str):
        client_query (str):
        conversation (str):

    Raises:
        errors.UnexpectedStatus: If the server returns an undocumented status code and Client.raise_on_unexpected_status is True.
        httpx2.TimeoutException: If the request takes longer than Client.timeout.

    Returns:
        ErrorBody | OperationStatusDto
    """

    return (
        await asyncio_detailed(
            workspace_id=workspace_id,
            operation_id=operation_id,
            client=client,
            principal_id=principal_id,
            client_query=client_query,
            conversation=conversation,
        )
    ).parsed
