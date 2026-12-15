use super::{DiagnosticInfo, ReadValueId, RequestHeader, ResponseHeader};
use crate::codec::{Decode, Decoder, Encode, Encoder};
use crate::error::Result;
use crate::node_id::{ExpandedNodeId, NodeId};
use crate::types::{DataValue, DateTime, LocalizedText, QualifiedName, StatusCode};

structure! {
    pub struct WriteValue {
        pub node_id: NodeId,
        pub attribute_id: u32,
        pub index_range: String,
        pub value: DataValue,
    }

    pub struct ViewDescription {
        pub view_id: NodeId,
        pub timestamp: DateTime,
        pub view_version: u32,
    }

    pub struct BrowseDescription {
        pub node_id: NodeId,
        pub browse_direction: i32,
        pub reference_type_id: NodeId,
        pub include_subtypes: bool,
        pub node_class_mask: u32,
        pub result_mask: u32,
    }

    pub struct ReferenceDescription {
        pub reference_type_id: NodeId,
        pub is_forward: bool,
        pub node_id: ExpandedNodeId,
        pub browse_name: QualifiedName,
        pub display_name: LocalizedText,
        pub node_class: i32,
        pub type_definition: ExpandedNodeId,
    }

    pub struct BrowseResult {
        pub status_code: StatusCode,
        pub continuation_point: Option<Vec<u8>>,
        pub references: Vec<ReferenceDescription>,
    }

    pub struct RelativePathElement {
        pub reference_type_id: NodeId,
        pub is_inverse: bool,
        pub include_subtypes: bool,
        pub target_name: QualifiedName,
    }

    pub struct RelativePath {
        pub elements: Vec<RelativePathElement>,
    }

    pub struct BrowsePath {
        pub starting_node: NodeId,
        pub relative_path: RelativePath,
    }

    pub struct BrowsePathTarget {
        pub target_id: ExpandedNodeId,
        pub remaining_path_index: u32,
    }

    pub struct BrowsePathResult {
        pub status_code: StatusCode,
        pub targets: Vec<BrowsePathTarget>,
    }

    pub struct ReadRequest {
        pub request_header: RequestHeader,
        pub max_age: f64,
        pub timestamps_to_return: i32,
        pub nodes_to_read: Vec<ReadValueId>,
    }

    pub struct ReadResponse {
        pub response_header: ResponseHeader,
        pub results: Vec<DataValue>,
        pub diagnostic_infos: Vec<DiagnosticInfo>,
    }

    pub struct WriteRequest {
        pub request_header: RequestHeader,
        pub nodes_to_write: Vec<WriteValue>,
    }

    pub struct WriteResponse {
        pub response_header: ResponseHeader,
        pub results: Vec<StatusCode>,
        pub diagnostic_infos: Vec<DiagnosticInfo>,
    }

    pub struct BrowseRequest {
        pub request_header: RequestHeader,
        pub view: ViewDescription,
        pub requested_max_references_per_node: u32,
        pub nodes_to_browse: Vec<BrowseDescription>,
    }

    pub struct BrowseResponse {
        pub response_header: ResponseHeader,
        pub results: Vec<BrowseResult>,
        pub diagnostic_infos: Vec<DiagnosticInfo>,
    }

    pub struct BrowseNextRequest {
        pub request_header: RequestHeader,
        pub release_continuation_points: bool,
        pub continuation_points: Vec<Option<Vec<u8>>>,
    }

    pub struct TranslateBrowsePathsToNodeIdsRequest {
        pub request_header: RequestHeader,
        pub browse_paths: Vec<BrowsePath>,
    }

    pub struct TranslateBrowsePathsToNodeIdsResponse {
        pub response_header: ResponseHeader,
        pub results: Vec<BrowsePathResult>,
        pub diagnostic_infos: Vec<DiagnosticInfo>,
    }
}
