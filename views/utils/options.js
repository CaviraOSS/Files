export const VIEW_OPTIONS = [
	{ value: 'list', text: 'list', label: 'List', icon: 'slider' },
	{ value: 'grid', text: 'grid', label: 'Grid', icon: 'grid' },
	{ value: 'columns', text: 'columns', label: 'Columns', icon: 'columns' },
];

export const SORT_OPTIONS = [
	{ value: 'name', label: 'Name' },
	{ value: 'modified', label: 'Date modified' },
	{ value: 'created', label: 'Date created' },
	{ value: 'accessed', label: 'Date accessed' },
	{ value: 'size', label: 'Size' },
	{ value: 'type', label: 'Type' },
	{ value: 'extension', label: 'Extension' },
	{ value: 'permissions', label: 'Permissions' },
	{ value: 'owner', label: 'Owner' },
];

export const SORT_ORDER = [
	{ value: 'asc', label: 'Ascending' },
	{ value: 'desc', label: 'Descending' },
];

export const GROUP_OPTIONS = [
	{ value: 'none', label: 'None' },
	{ value: 'name', label: 'Initial letter' },
	{ value: 'type', label: 'Type' },
	{ value: 'extension', label: 'Extension' },
	{ value: 'date', label: 'Date modified' },
	{ value: 'created', label: 'Date created' },
	{ value: 'accessed', label: 'Date accessed' },
	{ value: 'size', label: 'Size' },
	{ value: 'permissions', label: 'Permissions' },
	{ value: 'owner', label: 'Owner' },
];

export const SEARCH_SCOPES = [
	{ value: 'here', label: 'Current folder' },
	{ value: 'all', label: 'Subfolders' },
];
