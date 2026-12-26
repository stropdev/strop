; Strop additions, after the upstream highlights.
(function_item name: (identifier) @function.definition)
(function_signature_item name: (identifier) @function.definition)
(struct_item name: (type_identifier) @type.definition)
(enum_item name: (type_identifier) @type.definition)
(union_item name: (type_identifier) @type.definition)
(trait_item name: (type_identifier) @type.definition)
(type_item name: (type_identifier) @type.definition)

; Path qualifiers are not type names. Keep calls, references and macro
; sigils separate from their surrounding identifiers.
(scoped_identifier path: (scoped_identifier name: (identifier) @variable))
(reference_type "&" @operator)
(self_parameter "&" @operator)
(macro_invocation "!" @punctuation)
