; Strop additions, after the upstream highlights.
(function_definition
  declarator: (function_declarator declarator: [(identifier) (field_identifier)] @function.definition))
(function_definition
  declarator: (pointer_declarator
    declarator: (function_declarator declarator: [(identifier) (field_identifier)] @function.definition)))
(struct_specifier name: (type_identifier) @type.definition body: (_))
(union_specifier name: (type_identifier) @type.definition body: (_))
(enum_specifier name: (type_identifier) @type.definition body: (_))
